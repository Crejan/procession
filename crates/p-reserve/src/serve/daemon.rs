//! The daemon's state and what it does with a request: the connections and their subscriptions, the jobs, the
//! schedule's view of the pairs, the open repositories (`browse`), the question for the person's yes (`question`),
//! and the one counter of events. Nothing here reads a
//! socket; the connections of `conn` hand it lines, and what it says goes
//! into each connection's queue.
//!
//! **One lock.** The jobs, the subscriptions and the sequence number are behind one mutex, and an answer or an event
//! is queued while it is held, so that a client that asks for the state and subscribes in one request sees the answer
//! first and then only events that happened after it. Queueing never waits: a client whose queue is full is dropped,
//! and an event carries the whole changed object, so a client that comes back is right again after its next `status`.

use std::collections::{BTreeSet, HashMap};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::net::UnixStream;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{SyncSender, TrySendError};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use p_reserve_core::books::Books;
use p_reserve_core::engine::BackupSummary;
use p_reserve_core::maintenance::{Maintenance, MaintenanceCause, MaintenanceResult};
use p_reserve_core::marker::JobKind;
use p_reserve_core::platform::Platform;
use p_reserve_core::schedule::{Due, Hold, Policy};
use p_reserve_core::snapshot::fda::Access;
use p_reserve_core::snapshot::machine::Machine as SnapshotMachine;
use p_reserve_core::{Cause, Ledger, Pair};
use serde_json::{Value, json};

use super::proto::{self, Code, Line, MAX_MESSAGE, Request, Restore, Topic};
use crate::config::{Config, Keeping, RetentionConfig, TargetConfig};
use crate::health::assess_declared;
use crate::owner::{DEADLINE, Reading, Yes};
use crate::repo::{Failure, OpenedEngine};
use crate::site::{Limits, Targets};
use crate::write::Stopped;

mod browse;
mod question;
mod restore;
mod settings;
mod upkeep;

/// The jobs kept in memory once they are finished.
pub const RECENT_JOBS: usize = 100;
/// The connections served at once.
pub const MAX_CONNECTIONS: usize = 64;
/// The subscriptions of one connection.
pub const MAX_SUBSCRIPTIONS: usize = 8;
/// The messages queued for one connection before it is dropped as too slow.
pub const QUEUE: usize = 256;
/// How often the schedule looks, when nothing else makes it look sooner.
const TICK: Duration = Duration::from_secs(60);

/// What the daemon does with a repository. Its own code is the real one ([`Engine`]); a test supplies another.
pub trait Runner: Send + Sync {
    /// Back up the source of `pair` into its target: the repository is opened, one snapshot stored. Where none is, the
    /// run the ledger records, with its cause.
    fn backup(&self, config: &Config, pair: &Pair) -> Result<BackupSummary, Stopped>;
    /// What a prune of `target` keeps, asked now: the site's where it sets one, which binds, else the target's own.
    fn retention(&self, config: &Config, target: &TargetConfig) -> Result<Option<Keeping>, Failure> {
        let _ = config;
        Ok(target.retention.map(|retention| Keeping { retention, by_site: false }))
    }
    /// Make the repository of `target` where it is proven absent: `initialised` or `exists`.
    fn reprovision(&self, config: &Config, target: &str) -> Result<&'static str, Failure>;
    /// Open the repository of `target` to read it: connect and load its index.
    fn open(&self, config: &Config, target: &str) -> Result<Arc<OpenedEngine>, Failure>;
    /// Whether the daemon's process may read what the platform withholds from a program without the person's grant,
    /// asked now: the check a backup makes before it starts. `None` where the platform has no such grant.
    fn file_access(&self) -> Option<Access>;
}

/// The real runner: the commands' own functions.
pub struct Engine {
    /// The machine, asked anew for each backup and each `status`: the daemon runs for weeks, and Full Disk Access can
    /// change under it.
    pub machine: fn() -> SnapshotMachine,
}

impl Runner for Engine {
    fn backup(&self, config: &Config, pair: &Pair) -> Result<BackupSummary, Stopped> {
        let machine = (self.machine)();
        if machine.access == Some(Access::Unknown) {
            log("Full Disk Access could not be checked; the backup goes on");
        }
        let backed = crate::write::back_up(config, pair, &machine)?;
        if let Some(note) = &backed.note {
            log(&format!("backup {} -> {}: {note}", pair.source, pair.target));
        }
        Ok(backed.summary)
    }

    fn retention(&self, config: &Config, target: &TargetConfig) -> Result<Option<Keeping>, Failure> {
        config.from.retention_of(target)
    }

    fn reprovision(&self, config: &Config, target: &str) -> Result<&'static str, Failure> {
        let (_, at, password) = crate::maintain::target_of(config, target)?;
        crate::write::initialise(&at, &password)
    }

    fn open(&self, config: &Config, target: &str) -> Result<Arc<OpenedEngine>, Failure> {
        let (_, at, password) = crate::maintain::target_of(config, target)?;
        Ok(Arc::from(crate::repo::engine(&at, &password)?))
    }

    fn file_access(&self) -> Option<Access> {
        (self.machine)().access
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum JobState {
    Queued,
    Running,
    Cancelling,
    Finished,
}

impl JobState {
    fn name(self) -> &'static str {
        match self {
            JobState::Queued => "queued",
            JobState::Running => "running",
            JobState::Cancelling => "cancelling",
            JobState::Finished => "finished",
        }
    }
}

/// What a job is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    Backup,
    Reprovision,
    Restore,
    Maintain(Maintenance),
}

/// What a finished maintenance job counted: a prune or a check that did not get as far as counting has none, a restore
/// test always says how it ended. No name, no path, no word of the engine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Report {
    Pruned { forgotten: u64, kept: u64 },
    Checked { errors: u64, warnings: u64 },
    Tested(MaintenanceResult),
}

struct JobRecord {
    id: String,
    kind: Kind,
    target: String,
    source: Option<String>,
    state: JobState,
    /// An outcome's name, or `cancelled`.
    outcome: Option<&'static str>,
    started: u64,
    finished: Option<u64>,
    bytes: u64,
    files: u64,
    unreadable: u64,
    snapshot: Option<String>,
    /// For a reprovision: `initialised` or `exists`.
    repository: Option<&'static str>,
    /// Why a job that stored or made nothing failed, where its outcome does not say it.
    cause: Option<&'static str>,
    /// Of a finished prune, check or restore test.
    report: Option<Report>,
    cancel_requested: bool,
    /// The engine has been started: a cancel after that cannot stop it.
    engine_started: bool,
    cancel_late: bool,
}

impl JobRecord {
    fn json(&self) -> Value {
        let mut job = json!({
            "job": self.id,
            "kind": match self.kind {
                Kind::Backup => "backup",
                Kind::Reprovision => "reprovision",
                Kind::Restore => "restore",
                Kind::Maintain(task) => task.name(),
            },
            "target": self.target,
            "state": self.state.name(),
            "started": self.started,
            "bytes": self.bytes,
            "files": self.files,
            "unreadable": self.unreadable,
        });
        let object = job.as_object_mut().expect("an object");
        let mut put = |key: &str, value: Value| object.insert(key.to_owned(), value);
        if let Some(source) = &self.source {
            put("source", json!(source));
        }
        if let Some(outcome) = self.outcome {
            put("outcome", json!(outcome));
        }
        if let Some(finished) = self.finished {
            put("finished", json!(finished));
        }
        if let Some(snapshot) = &self.snapshot {
            put("snapshot", json!(snapshot));
        }
        if let Some(repository) = self.repository {
            put("repository", json!(repository));
        }
        if let Some(cause) = self.cause {
            put("cause", json!(cause));
        }
        match self.report {
            Some(Report::Pruned { forgotten, kept }) => {
                put("forgotten", json!(forgotten));
                put("kept", json!(kept));
            }
            Some(Report::Checked { errors, warnings }) => {
                put("errors", json!(errors));
                put("warnings", json!(warnings));
            }
            Some(Report::Tested(result)) => {
                let word = if result == MaintenanceResult::Ok { "verified" } else { result.name() };
                put("result", json!(word));
            }
            None => {}
        }
        if self.cancel_late {
            put("cancel_late", json!(true));
        }
        job
    }
}

/// Where a pair stood when the schedule last looked at it.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Stand {
    /// Its turn has not come.
    Later { next: u64 },
    /// A job for the pair runs, whoever started it.
    Running,
    /// Its turn has come and something holds it back.
    Deferred(Vec<Hold>),
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Standing {
    pair: Pair,
    stand: Stand,
}

impl Standing {
    fn json(&self) -> Value {
        let mut one = json!({"source": self.pair.source, "target": self.pair.target});
        match &self.stand {
            Stand::Later { next } => {
                one["state"] = json!("later");
                one["next"] = json!(next);
            }
            Stand::Running => one["state"] = json!("running"),
            Stand::Deferred(holds) => {
                one["state"] = json!("deferred");
                one["holds"] = json!(holds.iter().map(|h| h.name()).collect::<Vec<_>>());
            }
        }
        one
    }

    /// For the daemon's log: what a person reads to see why nothing runs.
    fn words(&self) -> String {
        let stand = match &self.stand {
            Stand::Later { .. } => "not due".to_owned(),
            Stand::Running => "running".to_owned(),
            Stand::Deferred(holds) => {
                format!("deferred: {}", holds.iter().map(|h| h.name()).collect::<Vec<_>>().join(", "))
            }
        };
        format!("schedule: {} -> {}: {stand}", self.pair.source, self.pair.target)
    }
}

struct Scheduled {
    /// What the person changes on a Mac, over the socket, takes effect at the next look.
    policy: Mutex<Policy>,
    platform: Arc<dyn Platform>,
}

impl Scheduled {
    fn policy(&self) -> Policy {
        *self.policy.lock().unwrap_or_else(|e| e.into_inner())
    }
}

enum Watch {
    Topics(Vec<Topic>),
    Job(String),
}

struct Sub {
    id: String,
    watch: Watch,
}

struct Conn {
    out: SyncSender<Vec<u8>>,
    /// Shut down when the connection is dropped by the daemon, so that its reader and writer end.
    kill: Option<UnixStream>,
    subs: Vec<Sub>,
    next_sub: u64,
    /// The queue of this connection's reading thread, once it has asked to read.
    reads: Option<SyncSender<browse::Queued>>,
    /// The peer's program, where it could be read: shown in the question, never decided on.
    program: Option<String>,
    /// The requests put on the reading thread's queue so far; each is numbered by it.
    arrived: u64,
    /// The person's yes of this connection.
    yes: Option<Yes>,
    /// A question of this connection that ended without a yes: the requests up to this number end the same way.
    no: Option<(u64, question::Closed)>,
}

#[derive(Default)]
struct State {
    seq: u64,
    next_job: u64,
    next_conn: u64,
    /// In the order they were accepted.
    jobs: Vec<JobRecord>,
    /// The writing job that holds each target's repository.
    holders: HashMap<String, String>,
    conns: HashMap<u64, Conn>,
    /// The schedule's view, in the configuration's order of pairs.
    standing: Vec<Standing>,
    /// What the subscribers of the topic `settings` were last told, on a Mac.
    settings: Option<Value>,
    /// When a pair's last backup job ended without a snapshot (a cancelled one leaves no ledger entry).
    gave_up: HashMap<Pair, SystemTime>,
    /// The repositories that have been read, by target.
    targets: HashMap<String, browse::Held>,
    next_question: u64,
    /// The question that is on the person's screen: one at a time.
    asking: Option<question::Asking>,
}

impl State {
    /// Forget a connection. With `kill` its socket is shut at once (a client that does not read); without, what is
    /// queued is still written and the writer closes the socket after it.
    fn drop_conn(&mut self, conn: u64, kill: bool) {
        let Some(gone) = self.conns.remove(&conn) else { return };
        if let Some(stream) = gone.kill.filter(|_| kill) {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        self.release(&browse::Reader::Conn(conn));
        self.withdraw(conn);
    }

    /// Queue `bytes` for `conn` without waiting; a connection whose queue is full or gone is dropped.
    fn send(&mut self, conn: u64, bytes: Vec<u8>) {
        if !self.queue(conn, bytes) {
            self.drop_slow(conn);
        }
    }

    /// Whether `bytes` are queued for `conn`, or there is no such connection to queue them for.
    fn queue(&self, conn: u64, bytes: Vec<u8>) -> bool {
        self.conns.get(&conn).is_none_or(|c| {
            !matches!(c.out.try_send(bytes), Err(TrySendError::Full(_) | TrySendError::Disconnected(_)))
        })
    }

    fn drop_slow(&mut self, conn: u64) {
        if self.conns.contains_key(&conn) {
            log("a client that does not read its answers was dropped");
            self.drop_conn(conn, true);
        }
    }

    fn emit(&mut self, topic: Topic, member: &str, job: Option<&str>, value: &Value) {
        self.seq += 1;
        let seq = self.seq;
        let mut lines = Vec::new();
        for (id, conn) in &self.conns {
            for sub in &conn.subs {
                let wanted = match &sub.watch {
                    Watch::Topics(topics) => topics.contains(&topic),
                    Watch::Job(watched) => topic == Topic::Jobs && job == Some(watched.as_str()),
                };
                if wanted {
                    lines.push((*id, proto::event(&sub.id, seq, topic, member, value.clone())));
                }
            }
        }
        // Dropping a client can itself be news (a repository nobody reads any more is closed), so the slow ones go
        // only once everybody has this event: the later event is queued after it.
        let slow: Vec<u64> = lines.into_iter().filter_map(|(id, line)| (!self.queue(id, line)).then_some(id)).collect();
        for id in slow {
            self.drop_slow(id);
        }
    }

    fn emit_job(&mut self, index: usize) {
        let value = self.jobs[index].json();
        let id = self.jobs[index].id.clone();
        self.emit(Topic::Jobs, "job", Some(&id), &value);
    }

    /// Put a job on the list, `queued`: its place there and its identifier.
    fn push_job(&mut self, boot: u64, kind: Kind, target: String, source: Option<String>) -> (usize, String) {
        self.next_job += 1;
        let id = format!("j-{:08x}-{}", boot as u32, self.next_job);
        self.jobs.push(JobRecord {
            id: id.clone(),
            kind,
            target,
            source,
            state: JobState::Queued,
            outcome: None,
            started: unix(SystemTime::now()),
            finished: None,
            bytes: 0,
            files: 0,
            unreadable: 0,
            snapshot: None,
            repository: None,
            cause: None,
            report: None,
            cancel_requested: false,
            engine_started: false,
            cancel_late: false,
        });
        (self.jobs.len() - 1, id)
    }

    fn find(&self, id: &str) -> Option<usize> {
        self.jobs.iter().position(|job| job.id == id)
    }

    /// The backup job of `pair` that has not finished, if there is one.
    fn job_of(&self, pair: &Pair) -> Option<&JobRecord> {
        self.jobs.iter().find(|job| {
            job.state != JobState::Finished
                && job.kind == Kind::Backup
                && job.target == pair.target
                && job.source.as_deref() == Some(pair.source.as_str())
        })
    }
}

/// What a connection remembers between its lines.
#[derive(Default)]
pub struct Session {
    greeted: bool,
    /// The connection ends after what is queued.
    pub close: bool,
}

/// What a job does.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    Backup(Pair),
    /// A backup the schedule started: where it stores a snapshot, the maintenance of its target follows (`upkeep`).
    Scheduled(Pair),
    /// `prune`, `check` or the restore test of a target; `scheduled` for one that follows a scheduled backup.
    Maintain {
        task: Maintenance,
        target: String,
        scheduled: bool,
    },
    Reprovision(String),
    /// What a `restore` asked; it writes to no repository and holds none.
    Restore(Restore),
}

/// Why a job was not accepted.
#[derive(Debug, PartialEq, Eq)]
pub enum Refused {
    ShuttingDown,
    Unsupported,
    Busy(String),
    /// The connection that asked under its yes is gone: nothing is started for it.
    Gone,
}

impl Plan {
    /// The kind of job, its target and, for a backup, its source.
    fn describe(&self) -> (Kind, String, Option<String>) {
        match self {
            Plan::Backup(pair) | Plan::Scheduled(pair) => {
                (Kind::Backup, pair.target.clone(), Some(pair.source.clone()))
            }
            Plan::Maintain { task, target, .. } => (Kind::Maintain(*task), target.clone(), None),
            Plan::Reprovision(target) => (Kind::Reprovision, target.clone(), None),
            Plan::Restore(asked) => (Kind::Restore, asked.target.clone(), None),
        }
    }
}

enum Finish {
    Cancelled,
    /// A maintenance job that ran or was held.
    Maintained {
        outcome: &'static str,
        cause: Option<&'static str>,
        report: Option<Report>,
    },
    Ended {
        outcome: &'static str,
        bytes: u64,
        files: u64,
        unreadable: u64,
        snapshot: Option<String>,
        repository: Option<&'static str>,
        cause: Option<&'static str>,
    },
}

impl Finish {
    fn failed() -> Finish {
        Finish::Ended {
            outcome: "failed",
            bytes: 0,
            files: 0,
            unreadable: 0,
            snapshot: None,
            repository: None,
            cause: None,
        }
    }
}

pub struct Daemon {
    /// What the daemon serves by: the configuration it read, with what a Mac's person chose laid over it (`settings`).
    config: Mutex<Arc<Config>>,
    /// On a Mac: what the choices are laid over, and the place of the person's own files.
    mac: Option<settings::Mac>,
    books: Books,
    runner: Arc<dyn Runner>,
    boot: u64,
    started: u64,
    can: Vec<&'static str>,
    schedule: Option<Scheduled>,
    /// A job ended: the schedule looks again without waiting for its next minute.
    look_again: AtomicBool,
    /// Whether this build can read and write a repository.
    engine: bool,
    /// What handing out a repository's contents takes on this machine.
    reading: Reading,
    /// How long a question waits for its answer.
    deadline: Duration,
    /// In a test: the time a question's deadline is measured by, which moves only when the test moves it.
    #[cfg(test)]
    question_clock: Mutex<Instant>,
    /// In a test: told of each pause of what waits its turn, a connection or a job by name.
    #[cfg(test)]
    told_of_turns: Mutex<Option<std::sync::mpsc::Sender<String>>>,
    /// The retention the site last set that a prune used, so that the log tells of a change once.
    retention_told: Mutex<Option<RetentionConfig>>,
    /// Held while the repository of a target is being opened, one per declared target.
    opening: HashMap<String, Mutex<()>>,
    stop: AtomicBool,
    state: Mutex<State>,
}

/// A line for the daemon's log (its standard error): fixed words and text that has been through `p_ermit::text`.
pub fn log(text: &str) {
    eprintln!("preserve serve: {text}");
}

fn unix(time: SystemTime) -> u64 {
    time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs())
}

impl Daemon {
    /// A daemon over `config` and `books`. `engine` says whether a repository can be read or written at all,
    /// `reading` what handing a peer a repository's contents takes on this machine.
    pub(crate) fn new(config: Config, books: Books, runner: Arc<dyn Runner>, engine: bool, reading: Reading) -> Daemon {
        let now = SystemTime::now();
        let mut can = vec!["jobs"];
        if engine {
            can.extend(["backup", "reprovision", "prune"]);
        }
        if engine && !matches!(reading, Reading::Never) {
            can.extend(["browse", "restore", "check", "verify"]);
        }
        if engine && matches!(reading, Reading::Asks(_)) {
            can.push("questions");
        }
        if engine && matches!(config.from, Targets::Site(_)) {
            can.push("target-from-site");
        }
        if matches!(config.from, Targets::Site(_)) {
            can.push("settings");
        }
        let opening = config.target.iter().map(|t| (t.name.clone(), Mutex::new(()))).collect();
        let mac = settings::Mac::of(&config);
        let daemon = Daemon {
            mac,
            config: Mutex::new(Arc::new(config)),
            books,
            runner,
            boot: unix(now),
            started: unix(now),
            can,
            schedule: None,
            look_again: AtomicBool::new(false),
            engine,
            reading,
            deadline: DEADLINE,
            #[cfg(test)]
            question_clock: Mutex::new(Instant::now()),
            #[cfg(test)]
            told_of_turns: Mutex::default(),
            retention_told: Mutex::new(None),
            opening,
            stop: AtomicBool::new(false),
            state: Mutex::new(State::default()),
        };
        // what is told of the settings from now on is what differs from this
        let settings = daemon.settings_json();
        daemon.lock().settings = settings;
        daemon
    }

    /// The time a question's deadline is measured by: the real clock's.
    fn question_time(&self) -> Instant {
        #[cfg(not(test))]
        {
            Instant::now()
        }
        #[cfg(test)]
        {
            *self.question_clock.lock().unwrap()
        }
    }

    /// The pause of what waits its turn: a request behind another's question, a restore behind another restore.
    fn wait_a_turn(&self, _who: impl Fn() -> String) {
        #[cfg(test)]
        if let Some(told) = self.told_of_turns.lock().unwrap().as_ref() {
            let _ = told.send(_who()); // nobody listens once the test has seen what it waited for
        }
        std::thread::sleep(crate::owner::POLL);
    }

    /// Keep a schedule by `policy`, its gates read from `platform`. Where no job can run there is none to keep.
    pub fn with_schedule(mut self, policy: Policy, platform: Arc<dyn Platform>) -> Daemon {
        if self.can.contains(&"backup") {
            self.can.push("schedule");
            self.schedule = Some(Scheduled { policy: Mutex::new(policy), platform });
        }
        self
    }

    /// Look at the schedule now, then once a minute and after each job, until `stop` is set.
    pub fn keep_schedule(self: &Arc<Self>, stop: &AtomicBool) {
        while !stop.load(Ordering::SeqCst) && !self.stopping() {
            self.look_again.store(false, Ordering::SeqCst);
            self.tick(SystemTime::now());
            let next = Instant::now() + TICK;
            while Instant::now() < next && !self.look_again.load(Ordering::SeqCst) && !stop.load(Ordering::SeqCst) {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    }

    /// One look of the schedule at every declared pair: start what is due and held by nothing, note what is held.
    pub fn tick(self: &Arc<Self>, now: SystemTime) {
        // Asked before the lock: pledge may take its time. What it says of the site bounds what a person may set.
        self.refresh_site();
        {
            let mut state = self.lock();
            self.notice_settings(&mut state);
        }
        let Some(schedule) = &self.schedule else { return };
        let policy = schedule.policy();
        let mut seen = BTreeSet::new();
        let mut standing = Vec::new();
        for declared in &self.config().pair {
            let pair = Pair::new(&declared.source, &declared.target);
            if !seen.insert(pair.clone()) {
                continue;
            }
            if self.stopping() {
                return;
            }
            // Without the ledger nothing says what is due: the pair is left as it was.
            if let Some(stand) = self.consider(schedule, &policy, &pair, now) {
                standing.push(Standing { pair, stand });
            }
        }
        let mut state = self.lock();
        if state.standing == standing {
            return;
        }
        for one in standing.iter().filter(|one| !state.standing.contains(one)) {
            log(&one.words());
        }
        state.standing = standing;
        let value = schedule_json(&policy, &state.standing);
        state.emit(Topic::Schedule, "schedule", None, &value);
    }

    fn consider(
        self: &Arc<Self>,
        schedule: &Scheduled,
        policy: &Policy,
        pair: &Pair,
        now: SystemTime,
    ) -> Option<Stand> {
        // A job for the pair counts as its run, one of this daemon's or one of a command beside it, which holds a
        // marker. Both are asked before the ledger is read: a job records before it finishes.
        let gave_up = {
            let state = self.lock();
            if state.job_of(pair).is_some() {
                return Some(Stand::Running);
            }
            state.gave_up.get(pair).copied()
        };
        match self.books.running_backups() {
            Ok(running) if running.contains(pair) => return Some(Stand::Running),
            Ok(_) => {}
            Err(e) => {
                log(&format!("the markers cannot be read: {}", p_reserve_core::text::for_log(&e.to_string())));
                return None;
            }
        }
        let ledger = match self.books.load() {
            Ok(ledger) => ledger,
            Err(e) => {
                log(&format!("the ledger cannot be read: {}", p_reserve_core::text::for_log(&e.to_string())));
                return None;
            }
        };
        let forced = match policy.due(now, ledger.entry(pair), gave_up) {
            Due::Later { next } => return Some(Stand::Later { next: unix(next) }),
            Due::Now { forced } => forced,
        };
        let mut holds = policy.holds(forced, schedule.platform.as_ref(), || self.config().reachable(&pair.target));
        if holds.is_empty() {
            match self.start_job(Plan::Scheduled(pair.clone()), None) {
                Ok(_) => return Some(Stand::Running),
                Err(Refused::Busy(_)) if self.lock().job_of(pair).is_some() => return Some(Stand::Running),
                Err(Refused::Busy(_)) => holds.push(Hold::Busy),
                Err(Refused::ShuttingDown | Refused::Unsupported | Refused::Gone) => return None,
            }
        }
        self.put_off(pair, now);
        Some(Stand::Deferred(holds))
    }

    fn put_off(&self, pair: &Pair, now: SystemTime) {
        match self.books.defer(pair.clone(), now) {
            Ok(Some(ledger)) => self.health_event(&ledger, pair),
            Ok(None) => {}
            Err(e) => log(&format!("the ledger cannot be written: {}", p_reserve_core::text::for_log(&e.to_string()))),
        }
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn stopping(&self) -> bool {
        self.stop.load(Ordering::SeqCst)
    }

    pub fn stop(&self) {
        self.stop.store(true, Ordering::SeqCst);
    }

    /// Admit a connection whose answers are queued on `out`: its number, or `None` at the limit.
    /// `program` is the peer's, as far as it could be read.
    pub fn register(&self, out: SyncSender<Vec<u8>>, kill: Option<UnixStream>, program: Option<String>) -> Option<u64> {
        let mut state = self.lock();
        if state.conns.len() >= MAX_CONNECTIONS {
            return None;
        }
        state.next_conn += 1;
        let id = state.next_conn;
        let conn =
            Conn { out, kill, subs: Vec::new(), next_sub: 0, reads: None, program, arrived: 0, yes: None, no: None };
        state.conns.insert(id, conn);
        Some(id)
    }

    /// The connection is over: its subscriptions and its reads end with it (a job it started goes on).
    pub fn unregister(&self, conn: u64) {
        self.lock().drop_conn(conn, false);
    }

    /// A line was longer than a request may be: say so; the connection ends after it.
    pub fn too_large(&self, conn: u64) {
        self.refuse(conn, None, Code::TooLarge, None);
    }

    fn send(&self, conn: u64, bytes: Vec<u8>) {
        self.lock().send(conn, bytes);
    }

    fn reply(&self, conn: u64, id: &str, result: Value) {
        self.send(conn, answer_bytes(id, result));
    }

    fn refuse(&self, conn: u64, id: Option<&str>, code: Code, reason: Option<&str>) {
        self.send(conn, proto::error(id, code, reason, None));
    }

    /// One line from `conn`: read it, and do what it asks.
    pub fn handle_line(self: &Arc<Self>, conn: u64, session: &mut Session, line: &[u8]) {
        let Line { id, request } = match proto::parse(line) {
            Ok(line) => line,
            Err(refused) => {
                if refused.code == Code::Unsupported && refused.reason == "wrong-version" {
                    session.close = true;
                }
                self.refuse(conn, refused.id.as_deref(), refused.code, Some(refused.reason));
                return;
            }
        };
        let id_ref = id.as_deref();
        if let Request::Hello { client } = &request {
            if session.greeted {
                self.refuse(conn, id_ref, Code::BadRequest, Some("hello-again"));
            } else {
                session.greeted = true;
                log(&format!("a client says hello: {}", p_reserve_core::text::for_log(client)));
                self.send(conn, proto::hello(id_ref, env!("CARGO_PKG_VERSION"), &self.can));
            }
            return;
        }
        if !session.greeted {
            self.refuse(conn, id_ref, Code::BadRequest, Some("hello-first"));
            return;
        }
        let id = id.unwrap_or_default();
        if self.stopping() {
            self.refuse(conn, Some(&id), Code::ShuttingDown, None);
            return;
        }
        // What hands out a repository's contents is not done here, beside the reader of the socket, but on the
        // connection's reading thread, where the person's yes stands before it (`question`).
        if proto::CONTENTS.contains(&request.name()) && !matches!(request, Request::Unserved(_)) {
            return self.queue_read(conn, &id, request);
        }
        match request {
            Request::Hello { .. } => {}
            Request::Status => self.status(conn, &id),
            Request::Health => match self.health(&self.books.load(), self.config().from.limits()) {
                Ok(health) => self.reply(conn, &id, health),
                Err(()) => self.refuse(conn, Some(&id), Code::Failed, None),
            },
            Request::Targets => {
                let mut state = self.lock();
                let targets = self.targets(&state);
                state.send(conn, answer_bytes(&id, json!({"targets": targets})));
            }
            Request::Sources => self.reply(conn, &id, json!({"sources": self.sources()})),
            Request::Jobs => {
                let state = self.lock();
                let jobs: Vec<Value> = state.jobs.iter().map(JobRecord::json).collect();
                drop(state);
                self.reply(conn, &id, json!({"jobs": jobs}));
            }
            Request::Job { job } => {
                let state = self.lock();
                match state.find(&job) {
                    Some(i) => {
                        let value = state.jobs[i].json();
                        drop(state);
                        self.reply(conn, &id, json!({"job": value}));
                    }
                    None => {
                        drop(state);
                        self.refuse(conn, Some(&id), Code::NotFound, None);
                    }
                }
            }
            Request::Subscribe { topics } if topics.contains(&Topic::Schedule) && self.schedule.is_none() => {
                self.refuse(conn, Some(&id), Code::Unsupported, Some("topic"));
            }
            Request::Subscribe { topics } if topics.contains(&Topic::Questions) && !self.can.contains(&"questions") => {
                self.refuse(conn, Some(&id), Code::Unsupported, Some("topic"));
            }
            Request::Subscribe { topics } if topics.contains(&Topic::Settings) && self.mac.is_none() => {
                self.refuse(conn, Some(&id), Code::Unsupported, Some("topic"));
            }
            Request::Subscribe { topics } => self.subscribe(conn, &id, Watch::Topics(topics)),
            Request::Attach { job } => self.attach(conn, &id, &job),
            Request::Unsubscribe { subscription } => {
                let mut state = self.lock();
                let removed = state.conns.get_mut(&conn).is_some_and(|c| {
                    let before = c.subs.len();
                    c.subs.retain(|s| s.id != subscription);
                    c.subs.len() != before
                });
                if removed {
                    state.send(conn, answer_bytes(&id, json!({"unsubscribed": true})));
                } else {
                    state.send(conn, proto::error(Some(&id), Code::NotFound, None, None));
                }
            }
            Request::Cancel { job } => self.cancel(conn, &id, &job),
            Request::Backup { source, target } => {
                let declared = self.config().pair.iter().any(|p| p.source == source && p.target == target);
                let plan = Plan::Backup(Pair::new(source, target));
                self.start_reply(conn, &id, if declared { Some(plan) } else { None });
            }
            Request::Reprovision { target } => {
                let plan = self.config().target(&target).map(|_| Plan::Reprovision(target));
                self.start_reply(conn, &id, plan);
            }
            Request::Decline { question } => self.decline(conn, &id, &question),
            Request::Settings(change) => self.change_settings(conn, &id, &change),
            // `check` and `verify` came through the gate above; a prune shows no name and asks nothing.
            Request::Maintain { task: Maintenance::Prune, ref target } => {
                if let Err((code, reason)) = self.request_maintenance(conn, &id, Maintenance::Prune, target) {
                    self.refuse(conn, Some(&id), code, reason);
                }
            }
            Request::Maintain { .. } | Request::Browse(_) | Request::Restore(_) => self.queue_read(conn, &id, request),
            // pledge may take its time, so this too is not done beside the reader of the socket.
            Request::FromSite if self.can.contains(&"target-from-site") => self.queue_read(conn, &id, request),
            Request::FromSite => self.refuse(conn, Some(&id), Code::Unsupported, None),
            Request::Unserved(_) => self.refuse(conn, Some(&id), Code::Unsupported, None),
        }
    }

    fn targets(&self, state: &State) -> Vec<Value> {
        self.config().target.iter().map(|t| state.target_json(&t.name)).collect()
    }

    fn start_reply(self: &Arc<Self>, conn: u64, id: &str, plan: Option<Plan>) {
        let Some(plan) = plan else {
            return self.refuse(conn, Some(id), Code::NotFound, None);
        };
        match self.start_job(plan, Some((conn, id))) {
            Ok(_) => {}
            Err(Refused::Busy(holder)) => {
                self.send(conn, proto::error(Some(id), Code::Busy, None, Some(("job", json!(holder)))));
            }
            Err(Refused::ShuttingDown) => self.refuse(conn, Some(id), Code::ShuttingDown, None),
            Err(Refused::Unsupported) => self.refuse(conn, Some(id), Code::Unsupported, None),
            // nobody to tell
            Err(Refused::Gone) => {}
        }
    }

    fn sources(&self) -> Vec<Value> {
        self.config()
            .source
            .iter()
            .map(|s| {
                let shown = p_reserve_core::text::escape_bytes_clipped(s.root().as_os_str().as_bytes(), 8192);
                json!({"name": s.name, "path": shown.text, "escaped": shown.flagged > 0 || shown.clipped})
            })
            .collect()
    }

    /// The health answer for `ledger`, or `Err` (the cause is logged) where the ledger cannot be read or the
    /// configuration's limits are not usable.
    fn health(
        &self,
        ledger: &Result<Ledger, p_reserve_core::books::BooksError>,
        site: Option<Option<Limits>>,
    ) -> Result<Value, ()> {
        let ledger = ledger.as_ref().map_err(|e| {
            log(&format!("the ledger cannot be read: {}", p_reserve_core::text::for_log(&e.to_string())))
        })?;
        let health = assess_declared(&self.config(), ledger, SystemTime::now(), site)
            .map_err(|e| log(&format!("the limits are not usable: {}", p_reserve_core::text::for_log(&e))))?;
        let mut value = serde_json::to_value(&health).map_err(|_| ())?;
        value["exit_code"] = json!(health.exit_code());
        Ok(value)
    }

    fn status(&self, conn: u64, id: &str) {
        // Asked before the lock: pledge may take its time.
        let site = self.refresh_site();
        // Asked before the lock is taken: it looks at the machine, not at the daemon's state.
        let access = self.runner.file_access();
        // The ledger is read while the lock is held: whatever event the answer's `seq` covers has its entry in it.
        let mut state = self.lock();
        // a hand edit of the person's excludes is news to whoever follows the settings, before this answer's `seq`
        self.notice_settings(&mut state);
        let Ok(health) = self.health(&self.books.load(), site) else {
            state.send(conn, proto::error(Some(id), Code::Failed, None, None));
            return;
        };
        let jobs: Vec<Value> = state.jobs.iter().map(JobRecord::json).collect();
        let targets = self.targets(&state);
        let mut result = json!({
            "daemon": {"version": env!("CARGO_PKG_VERSION"), "pid": std::process::id(), "started": self.started},
            "can": self.can,
            "targets": targets,
            "sources": self.sources(),
            "health": health,
            "jobs": jobs,
            "seq": state.seq,
        });
        if let Some(schedule) = &self.schedule {
            result["schedule"] = schedule_json(&schedule.policy(), &state.standing);
        }
        if self.can.contains(&"questions") {
            result["questions"] = json!(state.open_questions());
        }
        if let Some(access) = access {
            result["file_access"] = json!(access.name());
        }
        if let Some(settings) = self.settings_json() {
            result["settings"] = settings;
        }
        state.send(conn, answer_bytes(id, result));
    }

    fn subscribe(&self, conn: u64, id: &str, watch: Watch) {
        let mut state = self.lock();
        let seq = state.seq;
        let Some(c) = state.conns.get_mut(&conn) else { return };
        if c.subs.len() >= MAX_SUBSCRIPTIONS {
            state.send(conn, proto::error(Some(id), Code::Refused, Some("too-many-subscriptions"), None));
            return;
        }
        c.next_sub += 1;
        let sub = format!("s{}", c.next_sub);
        c.subs.push(Sub { id: sub.clone(), watch });
        state.send(conn, answer_bytes(id, json!({"subscription": sub, "seq": seq})));
    }

    fn attach(&self, conn: u64, id: &str, job: &str) {
        let mut state = self.lock();
        let Some(index) = state.find(job) else {
            state.send(conn, proto::error(Some(id), Code::NotFound, None, None));
            return;
        };
        let (seq, present) = (state.seq, state.jobs[index].json());
        let Some(c) = state.conns.get_mut(&conn) else { return };
        if c.subs.len() >= MAX_SUBSCRIPTIONS {
            state.send(conn, proto::error(Some(id), Code::Refused, Some("too-many-subscriptions"), None));
            return;
        }
        c.next_sub += 1;
        let sub = format!("s{}", c.next_sub);
        c.subs.push(Sub { id: sub.clone(), watch: Watch::Job(job.to_owned()) });
        state.send(conn, answer_bytes(id, json!({"subscription": sub, "seq": seq, "job": present})));
    }

    /// `cancel`: answers at once. Honoured while the job has not started the engine; after that the engine cannot be
    /// stopped, so the job ends with its real outcome and says `cancel_late`.
    fn cancel(&self, conn: u64, id: &str, job: &str) {
        let mut state = self.lock();
        let Some(index) = state.find(job) else {
            state.send(conn, proto::error(Some(id), Code::NotFound, None, None));
            return;
        };
        let record = &mut state.jobs[index];
        if record.state != JobState::Finished && !record.cancel_requested {
            record.cancel_requested = true;
            record.state = JobState::Cancelling;
            state.emit_job(index);
        }
        let value = state.jobs[index].json();
        state.send(conn, answer_bytes(id, json!({"job": value})));
    }

    /// Accept a job and run it: its identifier, or why not. The job runs on a thread of its own and goes on whatever
    /// happens to the connection that asked. `asked_by` is that connection and its request: it is answered
    /// (`accepted`, with the job) before the first event about the job is queued, so that it knows the job's name
    /// when it reads of it.
    pub fn start_job(self: &Arc<Self>, plan: Plan, asked_by: Option<(u64, &str)>) -> Result<String, Refused> {
        let id = self.accept_job(&plan, asked_by)?;
        self.spawn_job(&id, plan);
        Ok(id)
    }

    /// The first half of [`Daemon::start_job`]: the job is on the list, `queued`, and a writing one holds its repository.
    /// A cancel that comes now is a cancel before anything started.
    fn accept_job(&self, plan: &Plan, asked_by: Option<(u64, &str)>) -> Result<String, Refused> {
        if self.stopping() {
            return Err(Refused::ShuttingDown);
        }
        let (kind, target, source) = plan.describe();
        let writes = kind != Kind::Restore;
        // What the daemon does by itself needs no more than what it did to get there.
        let needs = match plan {
            Plan::Restore(_) => "restore",
            Plan::Maintain { task, scheduled: false, .. } => task.name(),
            _ => "backup",
        };
        if !self.can.contains(&needs) {
            return Err(Refused::Unsupported);
        }
        let mut state = self.lock();
        if matches!(plan, Plan::Backup(_) | Plan::Scheduled(_)) {
            // the excludes a backup reads are the file as it is now
            self.notice_settings(&mut state);
        }
        // What is asked under the person's yes starts nothing for a connection that is gone.
        let under_a_yes = matches!(kind, Kind::Restore | Kind::Maintain(Maintenance::Check | Maintenance::Verify));
        if under_a_yes && asked_by.is_some_and(|(conn, _)| !state.conns.contains_key(&conn)) {
            return Err(Refused::Gone);
        }
        if writes {
            if let Some(holder) = state.holders.get(&target) {
                return Err(Refused::Busy(holder.clone()));
            }
        } else {
            let mut unended = state.jobs.iter().filter(|j| j.kind == Kind::Restore && j.state != JobState::Finished);
            if let Some(first) = unended.next()
                && unended.count() + 1 >= restore::MAX_RESTORES
            {
                return Err(Refused::Busy(first.id.clone()));
            }
        }
        let (index, id) = state.push_job(self.boot, kind, target.clone(), source);
        if writes {
            state.holders.insert(target, id.clone());
        }
        if let Some((conn, request)) = asked_by {
            state.send(conn, answer_bytes(request, json!({"accepted": true, "job": id})));
        }
        state.emit_job(index);
        Ok(id)
    }

    fn spawn_job(self: &Arc<Self>, id: &str, plan: Plan) {
        let daemon = Arc::clone(self);
        let job = id.to_owned();
        let spawned = std::thread::Builder::new().name(format!("job-{id}")).spawn(move || daemon.run_job(&job, &plan));
        if let Err(e) = spawned {
            log(&format!("a job could not be started: {e}"));
            self.finish(id, Finish::failed());
        }
    }

    /// The thread of a job, which goes on with the jobs that follow it.
    fn run_job(&self, id: &str, plan: &Plan) {
        let mut now = Some((id.to_owned(), plan.clone()));
        while let Some((id, plan)) = now.take() {
            match catch_unwind(AssertUnwindSafe(|| self.work(&id, &plan))) {
                Ok(next) => now = next,
                Err(_) => {
                    // The marker was dropped with the panic and stays: the next start finds the job interrupted.
                    log("a job stopped on a fault of the program");
                    if let Plan::Maintain { task, target, .. } = &plan {
                        let cause = MaintenanceCause::failure(p_reserve_core::Outcome::Failed, None);
                        self.record_maintenance(target, *task, (MaintenanceResult::Failed, Some(cause)));
                    }
                    self.finish(&id, Finish::failed());
                }
            }
        }
    }

    fn work(&self, id: &str, plan: &Plan) -> upkeep::Next {
        let (kind, pairs) = match plan {
            // It waits its turn before it runs, and writes no marker.
            Plan::Restore(asked) => {
                self.restore_job(id, asked);
                return None;
            }
            Plan::Maintain { task, target, scheduled } => return self.maintain(id, *task, target, *scheduled),
            Plan::Backup(pair) | Plan::Scheduled(pair) => (JobKind::Backup, vec![pair.clone()]),
            Plan::Reprovision(target) => (
                JobKind::Reprovision,
                self.config()
                    .pair
                    .iter()
                    .filter(|p| p.target == *target)
                    .map(|p| Pair::new(&p.source, &p.target))
                    .collect(),
            ),
        };
        self.set_running(id);
        let Some(marker) = self.begin(id, kind, pairs, None) else {
            self.finish(id, Finish::failed());
            return None;
        };
        if !self.enter_engine(id) {
            // Cancelled before anything was stored: no ledger entry, and the marker goes.
            let _ = marker.end();
            self.finish(id, Finish::Cancelled);
            return None;
        }
        match plan {
            Plan::Restore(_) | Plan::Maintain { .. } => unreachable!("returned above"),
            Plan::Backup(pair) | Plan::Scheduled(pair) => {
                let (run, summary) = match self.runner.backup(&self.config(), pair) {
                    Ok(summary) => (summary.run(), Some(summary)),
                    Err(stopped) => {
                        let words = crate::write::run_words(&stopped);
                        log(&format!("backup {} -> {}: {words}", pair.source, pair.target));
                        (stopped.run, None)
                    }
                };
                let ledger = match self.books.record(pair.clone(), run, SystemTime::now()) {
                    Ok(ledger) => ledger,
                    Err(e) => {
                        // The marker stays: the entry is not in the ledger, so the next start says so.
                        log(&format!(
                            "the ledger cannot be written: {}",
                            p_reserve_core::text::for_log(&e.to_string())
                        ));
                        drop(marker);
                        self.finish(id, Finish::failed());
                        return None;
                    }
                };
                self.end(Some(marker));
                self.health_event(&ledger, pair);
                let follows = matches!(plan, Plan::Scheduled(_)) && run.outcome.stored_snapshot();
                let next = if follows { self.following(&pair.target, None) } else { None };
                let (bytes, files, snapshot) =
                    summary.map_or((0, 0, None), |s| (s.added_bytes, s.files, Some(s.snapshot)));
                self.finish_then(
                    id,
                    Finish::Ended {
                        outcome: run.outcome.name(),
                        bytes,
                        files,
                        unreadable: run.unreadable,
                        snapshot,
                        repository: None,
                        cause: run.cause.map(Cause::name),
                    },
                    next,
                )
            }
            Plan::Reprovision(target) => {
                let result = self.runner.reprovision(&self.config(), target);
                // A reprovision records no run: the marker goes, the ledger is not touched.
                self.end(Some(marker));
                let (outcome, repository, cause) = match result {
                    Ok(state) => ("ok", Some(state), None),
                    Err(failure) => {
                        log(&format!("reprovision {target}: {}", failure.detail));
                        (failure.outcome.name(), None, failure.cause.map(Cause::name))
                    }
                };
                self.finish(
                    id,
                    Finish::Ended { outcome, bytes: 0, files: 0, unreadable: 0, snapshot: None, repository, cause },
                );
                None
            }
        }
    }

    fn set_running(&self, id: &str) {
        let mut state = self.lock();
        if let Some(i) = state.find(id)
            && state.jobs[i].state == JobState::Queued
        {
            state.jobs[i].state = JobState::Running;
            state.emit_job(i);
        }
    }

    /// Whether the job may start the engine: not if a cancel came first. From here a cancel is late.
    fn enter_engine(&self, id: &str) -> bool {
        let mut state = self.lock();
        let Some(i) = state.find(id) else { return false };
        if state.jobs[i].cancel_requested {
            return false;
        }
        state.jobs[i].engine_started = true;
        true
    }

    fn health_event(&self, ledger: &Ledger, pair: &Pair) {
        let site = self.config().from.limits();
        let Ok(health) = assess_declared(&self.config(), ledger, SystemTime::now(), site) else { return };
        let Some(one) = health.pairs.iter().find(|p| p.source == pair.source && p.target == pair.target) else {
            return;
        };
        if let Ok(value) = serde_json::to_value(one) {
            self.lock().emit(Topic::Health, "pair", None, &value);
        }
    }

    fn finish(&self, id: &str, how: Finish) {
        self.finish_then(id, how, None);
    }

    /// End the job and, under the same lock, put `next` on the list as holder of the same repository: what is to be
    /// run now. Nothing follows a job that somebody asked to cancel, or in a daemon that is stopping.
    fn finish_then(&self, id: &str, how: Finish, next: Option<Plan>) -> upkeep::Next {
        let mut state = self.lock();
        let i = state.find(id)?;
        let job = &mut state.jobs[i];
        match how {
            Finish::Cancelled => job.outcome = Some("cancelled"),
            Finish::Maintained { outcome, cause, report } => {
                job.outcome = Some(outcome);
                job.cause = cause;
                job.report = report;
                job.cancel_late = job.cancel_requested && job.engine_started;
            }
            Finish::Ended { outcome, bytes, files, unreadable, snapshot, repository, cause } => {
                job.cause = cause;
                job.outcome = Some(outcome);
                job.bytes = bytes;
                job.files = files;
                job.unreadable = unreadable;
                job.snapshot = snapshot;
                job.repository = repository;
                job.cancel_late = job.cancel_requested && job.engine_started;
            }
        }
        job.state = JobState::Finished;
        job.finished = Some(unix(SystemTime::now()));
        let target = job.target.clone();
        let next = next.filter(|_| !job.cancel_requested && !self.stopping());
        let backup_of =
            (job.kind == Kind::Backup).then(|| job.source.as_ref().map(|source| Pair::new(source, &target))).flatten();
        let stored = matches!(job.outcome, Some("ok" | "incomplete"));
        if let Some(pair) = backup_of {
            if stored {
                state.gave_up.remove(&pair);
            } else {
                state.gave_up.insert(pair, SystemTime::now());
            }
        }
        self.look_again.store(true, Ordering::SeqCst);
        if state.holders.get(&target).is_some_and(|holder| holder == id) {
            state.holders.remove(&target);
        }
        state.emit_job(i);
        // A restore read from the open repository as one of its readers.
        state.release(&browse::Reader::Job(id.to_owned()));
        let next = next.map(|plan| {
            let (kind, target, source) = plan.describe();
            let (index, id) = state.push_job(self.boot, kind, target.clone(), source);
            state.holders.insert(target, id.clone());
            state.emit_job(index);
            (id, plan)
        });
        let finished = state.jobs.iter().filter(|j| j.state == JobState::Finished).count();
        for _ in RECENT_JOBS..finished {
            if let Some(oldest) = state.jobs.iter().position(|j| j.state == JobState::Finished) {
                state.jobs.remove(oldest);
            }
        }
        next
    }
}

/// The schedule as `status` and its events give it.
fn schedule_json(policy: &Policy, standing: &[Standing]) -> Value {
    json!({
        "every": policy.every.as_secs(),
        "max_age": policy.max_age.as_secs(),
        "pairs": standing.iter().map(Standing::json).collect::<Vec<_>>(),
    })
}

/// `answer`, or `too-large` where the result would not fit a message.
fn answer_bytes(id: &str, result: Value) -> Vec<u8> {
    let bytes = proto::answer(id, result);
    if bytes.len() > MAX_MESSAGE + 1 { proto::error(Some(id), Code::TooLarge, None, None) } else { bytes }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{Receiver, Sender, channel, sync_channel};
    use std::time::{Duration, Instant};

    use p_reserve_core::Outcome;
    use p_reserve_core::engine::{
        BrowseError, CheckSummary, EngineError, Node, NodeKind, PruneSummary, RestoreStep, RestoreSummary, Retention,
        Slice, Snapshot,
    };
    use p_reserve_core::marker::Job;
    use p_reserve_core::platform::Fixed;

    use super::*;
    use crate::config::{PairConfig, SourceConfig, TargetConfig};
    use crate::guard::{HANG_GUARD, until};
    use crate::owner::YES_LASTS;
    use crate::owner::fake::Person;

    /// A runner that stays in the engine until the test lets it out: `entered` says the engine was started, `go`
    /// ends it with a summary (`Ok`) or a failure (`Err`).
    struct Gated {
        entered: Mutex<Sender<()>>,
        go: Mutex<Receiver<Result<BackupSummary, ()>>>,
        reads: Arc<Reads>,
    }

    impl Runner for Gated {
        fn backup(&self, _config: &Config, _pair: &Pair) -> Result<BackupSummary, Stopped> {
            self.entered.lock().unwrap().send(()).unwrap();
            match self.go.lock().unwrap().recv().unwrap() {
                Ok(summary) => Ok(summary),
                Err(()) => Err(crate::repo::plain("the repository said no").into()),
            }
        }

        fn reprovision(&self, _config: &Config, _target: &str) -> Result<&'static str, Failure> {
            Ok("initialised")
        }

        fn open(&self, _config: &Config, _target: &str) -> Result<Arc<OpenedEngine>, Failure> {
            self.reads.opens.fetch_add(1, Ordering::SeqCst);
            Ok(Arc::clone(&self.reads) as Arc<OpenedEngine>)
        }

        fn file_access(&self) -> Option<Access> {
            None
        }
    }

    /// A repository in memory: what it holds, how often it was opened, and whether reading it fails.
    #[derive(Default)]
    struct Reads {
        opens: AtomicUsize,
        asked: AtomicUsize,
        /// This many questions fail before one is answered.
        failures: AtomicUsize,
        stale: AtomicBool,
        entries: Mutex<Vec<Node>>,
        /// Where a test holds a restore: it says it stands and waits to be let go, while it plans and while it writes.
        restoring: Mutex<Option<(Sender<()>, Receiver<()>)>>,
        /// What a check finds wrong; nothing for a sound repository.
        damage: Mutex<Vec<String>>,
        /// The checks and prunes that ran, in order.
        kept_in_order: Mutex<Vec<&'static str>>,
    }

    const SNAPSHOT: &str = "5f3a000000000000000000000000000000000000000000000000000000000001";

    impl Reads {
        fn hold(&self) {
            if let Some((stands, go)) = self.restoring.lock().unwrap().as_ref() {
                stands.send(()).unwrap();
                go.recv().unwrap();
            }
        }

        /// Hold the restores from now on: what says one stands, and what lets it go.
        fn hold_restores(&self) -> (Receiver<()>, Sender<()>) {
            let ((stands, stood), (go, gone)) = (channel(), channel());
            *self.restoring.lock().unwrap() = Some((stands, gone));
            (stood, go)
        }

        fn answer<T>(&self, value: T) -> Result<T, BrowseError> {
            self.asked.fetch_add(1, Ordering::SeqCst);
            if self.failures.fetch_update(Ordering::SeqCst, Ordering::SeqCst, |n| n.checked_sub(1)).is_ok() {
                let error = EngineError { outcome: p_reserve_core::Outcome::Failed, detail: "not in index".into() };
                return Err(BrowseError::Failed(error));
            }
            Ok(value)
        }
    }

    impl p_reserve_core::engine::Engine for Reads {
        fn snapshots(&self) -> Result<Vec<Snapshot>, EngineError> {
            Ok(Vec::new())
        }
        fn list(&self, _: &str, _: &str) -> Result<Vec<Node>, EngineError> {
            unreachable!("the daemon lists by bytes")
        }
        fn resolve(&self, _: &str) -> Result<String, BrowseError> {
            Ok(SNAPSHOT.to_owned())
        }
        fn directory(&self, _: &str, _: &[u8]) -> Result<Vec<Node>, BrowseError> {
            self.answer(self.entries.lock().unwrap().clone())
        }
        fn read_at(&self, _: &str, _: &[u8], _: u64, _: usize) -> Result<Slice, BrowseError> {
            self.answer(Slice { bytes: b"hi".to_vec(), size: 2 })
        }
        fn stale(&self) -> bool {
            self.stale.load(Ordering::SeqCst)
        }
        fn dump(&self, _: &str, _: &str, _: &mut dyn std::io::Write) -> Result<u64, EngineError> {
            unreachable!("not read by the daemon")
        }
        fn restore(&self, _: &str, _: &str, _: &std::path::Path) -> Result<RestoreSummary, EngineError> {
            unreachable!("the daemon restores by bytes")
        }
        fn restore_while(
            &self,
            _: &str,
            _: &[u8],
            _: &std::path::Path,
            go_on: &dyn Fn(RestoreStep) -> bool,
        ) -> Result<Option<RestoreSummary>, EngineError> {
            self.hold();
            if !go_on(RestoreStep::Planning) || !go_on(RestoreStep::Writing) {
                return Ok(None);
            }
            self.hold();
            Ok(Some(RestoreSummary { files: 1, bytes: 2 }))
        }
        fn backup(&self, _: &std::path::Path, _: &[String]) -> Result<BackupSummary, EngineError> {
            unreachable!("a backup opens its own")
        }
        fn backup_as(
            &self,
            _: &std::path::Path,
            _: &std::path::Path,
            _: &[String],
            _: &[String],
        ) -> Result<BackupSummary, EngineError> {
            unreachable!("a backup opens its own")
        }
        fn backup_file(&self, _: &std::path::Path, _: &[String]) -> Result<BackupSummary, EngineError> {
            unreachable!("a backup opens its own")
        }
        fn prune(
            &self,
            _: &Retention,
            _: &p_reserve_core::engine::PruneLimits,
            dry_run: bool,
        ) -> Result<PruneSummary, EngineError> {
            self.kept_in_order.lock().unwrap().push("prune");
            Ok(PruneSummary { forgotten: vec![SNAPSHOT.to_owned()], kept: 3, reclaimable_bytes: 0, dry_run })
        }
        fn check(&self, _: Option<(u32, u32)>) -> Result<CheckSummary, EngineError> {
            self.kept_in_order.lock().unwrap().push("check");
            let errors = self.damage.lock().unwrap().clone();
            Ok(CheckSummary { errors, warnings: Vec::new(), read_subset: None })
        }
    }

    struct World {
        root: std::path::PathBuf,
        daemon: Arc<Daemon>,
        entered: Receiver<()>,
        go: Sender<Result<BackupSummary, ()>>,
        reads: Arc<Reads>,
        /// Last, so that it is removed after the jobs have ended (`drop` below).
        _dir: tempfile::TempDir,
    }

    impl Drop for World {
        /// A job that a test leaves in the gate fails when the gate is dropped and then writes its record under `root`,
        /// which would make the directory again after it was removed. The jobs end first.
        fn drop(&mut self) {
            self.daemon.stop();
            until("the jobs of the world ending", || {
                let _ = self.go.send(Err(()));
                (self.daemon.lock().jobs.iter().all(|j| j.state == JobState::Finished)).then_some(())
            });
        }
    }

    /// The machine as the gates see it, changeable while the daemon runs.
    #[derive(Default)]
    struct Machine(Mutex<Fixed>);

    impl Platform for Machine {
        fn idle(&self) -> Option<Duration> {
            self.0.lock().unwrap().idle
        }
        fn external_power(&self) -> Option<bool> {
            self.0.lock().unwrap().external_power
        }
        fn network(&self) -> Option<bool> {
            self.0.lock().unwrap().network
        }
    }

    fn world_with(engine: bool, reading: Reading) -> World {
        world_built(engine, reading, DEADLINE, None)
    }

    fn world_scheduled(schedule: (Policy, Arc<Machine>)) -> World {
        world_built(true, Reading::Free, DEADLINE, Some(schedule))
    }

    /// A Mac: contents need the yes of `Person`, who says nothing until told to.
    fn world_asking(deadline: Duration) -> (World, Arc<Person>) {
        let person = Arc::new(Person::default());
        let reading = Reading::Asks(Arc::clone(&person) as Arc<dyn crate::owner::Owner>);
        (world_built(true, reading, deadline, None), person)
    }

    fn world_built(
        engine: bool,
        reading: Reading,
        deadline: Duration,
        schedule: Option<(Policy, Arc<Machine>)>,
    ) -> World {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let config = Config {
            ledger: Some(root.join("state/ledger.prom")),
            pair: ["a", "b"]
                .map(|t| PairConfig { source: "home".into(), target: t.into(), freshness: Default::default() })
                .into(),
            target: ["a", "b"]
                .map(|t| TargetConfig {
                    name: t.into(),
                    repository: Some("unused".into()),
                    password_file: root.join("pw"),
                    lock_file: None,
                    options: Default::default(),
                    sftp: None,
                    retention: None,
                    check: None,
                    prune: None,
                    upload_limit_kib: None,
                    upload_limit_hours: None,
                    writer: true,
                })
                .into(),
            source: vec![SourceConfig {
                name: "home".into(),
                path: Some(root.join("home")),
                snapshot: None,
                dump: None,
                zfs: None,
            }],
            ..Config::default()
        };
        let books = crate::write::open_books(&config, None).ok().unwrap();
        let (entered_tx, entered) = channel();
        let (go, go_rx) = channel();
        let reads = Arc::new(Reads::default());
        let runner = Gated { entered: Mutex::new(entered_tx), go: Mutex::new(go_rx), reads: Arc::clone(&reads) };
        let mut daemon = Daemon::new(config, books, Arc::new(runner), engine, reading);
        daemon.deadline = deadline;
        if let Some((policy, machine)) = schedule {
            daemon = daemon.with_schedule(policy, machine);
        }
        World { root, daemon: Arc::new(daemon), entered, go, reads, _dir: dir }
    }

    fn world() -> World {
        world_with(true, Reading::Free)
    }

    fn summary() -> BackupSummary {
        BackupSummary { snapshot: "abc".into(), added_bytes: 10, unreadable: 0, files: 2, bytes: 30 }
    }

    fn markers(w: &World) -> usize {
        std::fs::read_dir(w.root.join("state/markers")).map_or(0, Iterator::count)
    }

    /// A client of the daemon without a socket: lines in, what was queued out.
    struct Client {
        daemon: Arc<Daemon>,
        conn: u64,
        session: Session,
        out: Receiver<Vec<u8>>,
    }

    impl Client {
        fn with_queue(daemon: &Arc<Daemon>, queue: usize) -> Client {
            Client::of(daemon, queue, None)
        }

        /// A client whose program the daemon read as `program`.
        fn of(daemon: &Arc<Daemon>, queue: usize, program: Option<&str>) -> Client {
            let (tx, out) = sync_channel(queue);
            let conn = daemon.register(tx, None, program.map(str::to_owned)).unwrap();
            let mut client = Client { daemon: Arc::clone(daemon), conn, session: Session::default(), out };
            client.say(r#"{"schema_version":1,"type":"hello","client":"test"}"#);
            client
        }

        fn new(daemon: &Arc<Daemon>) -> Client {
            let client = Client::with_queue(daemon, QUEUE);
            assert_eq!(client.next()["type"], "hello");
            client
        }

        fn say(&mut self, line: &str) {
            self.daemon.handle_line(self.conn, &mut self.session, line.as_bytes());
        }

        fn next(&self) -> Value {
            serde_json::from_slice(&self.out.recv_timeout(HANG_GUARD).expect("a message")).unwrap()
        }

        fn ask(&mut self, line: &str) -> Value {
            self.say(line);
            self.next()
        }

        fn request_of(&mut self, kind: &str) -> Value {
            self.ask(&format!(r#"{{"schema_version":1,"type":"{kind}","id":"1"}}"#))
        }

        fn backup(&mut self, id: &str, target: &str) -> Value {
            let line =
                format!(r#"{{"schema_version":1,"type":"backup","id":"{id}","source":"home","target":"{target}"}}"#);
            self.ask(&line)
        }

        fn job(&mut self, job: &str) -> Value {
            let line = format!(r#"{{"schema_version":1,"type":"job","id":"j","job":"{job}"}}"#);
            self.ask(&line)["result"]["job"].clone()
        }

        fn cancel(&mut self, job: &str) -> Value {
            let line = format!(r#"{{"schema_version":1,"type":"cancel","id":"c","job":"{job}"}}"#);
            self.ask(&line)
        }

        fn wait_finished(&mut self, job: &str) -> Value {
            until(&format!("the end of job {job}"), || {
                Some(self.job(job)).filter(|record| record["state"] == "finished")
            })
        }
    }

    /// Wait for what a thread of the daemon does and tells no client of.
    fn wait_until(what: &str, done: impl Fn() -> bool) {
        until(what, || done().then_some(()));
    }

    /// From now on: each pause of what waits its turn, by name.
    fn turns(w: &World) -> Receiver<String> {
        let (told, turns) = channel();
        *w.daemon.told_of_turns.lock().unwrap() = Some(told);
        turns
    }

    /// Wait until `who` (a job, or `conn N`) has found that it is not its turn.
    fn waits(turns: &Receiver<String>, who: &str) {
        wait_until(&format!("{who} waiting its turn"), || turns.try_iter().any(|told| told == who));
    }

    fn accepted(reply: &Value) -> String {
        assert_eq!(reply["result"]["accepted"], true, "{reply}");
        reply["result"]["job"].as_str().unwrap().to_owned()
    }

    #[test]
    fn on_a_mac_the_daemon_takes_the_target_from_pledge_and_gives_the_new_password_in_one_answer() {
        use crate::site::model::{Model, answer};
        use crate::site::{Targets, Without};

        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        let pledge = Model::new(Err(Without::NoBackup));
        let mac: Targets = pledge.mac(&root.join("support"), &root.join("agent.sock"));
        let file = root.join("p-reserve.toml");
        let text = format!(
            "ledger = \"{}\"\n[[source]]\nname = \"home\"\npath = \"{}\"\n[[pair]]\nsource = \"home\"\n\
             target = \"site\"\n",
            root.join("state/ledger.prom").display(),
            root.display(),
        );
        std::fs::write(&file, text).unwrap();
        std::fs::set_permissions(&file, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
        let config = Config::load(&file, &mac).unwrap().unwrap();
        let books = crate::write::open_books(&config, None).ok().unwrap();
        // the real runner, so that a job and a read go the way they go in `preserve serve`
        let runner = Engine {
            // without the question of a Mac about what the test's process may read
            machine: || {
                let mut machine = SnapshotMachine::system();
                machine.access = None;
                machine
            },
        };
        let daemon = Arc::new(Daemon::new(config, books, Arc::new(runner), true, Reading::Free));
        let mut client = Client::new(&daemon);
        let status = client.request_of("status")["result"].clone();
        assert!(status["can"].as_array().unwrap().contains(&json!("target-from-site")), "{status}");
        assert_eq!(status["targets"], json!([{"name": "site", "open": false}]));

        for (without, code) in
            [(Without::NoBackup, "no-backup"), (Without::NotAdmitted, "unsupported"), (Without::Unreachable, "failed")]
        {
            pledge.says(Err(without));
            assert_eq!(client.request_of("target.from-site")["code"], code);
            let listed = client.ask(r#"{"schema_version":1,"type":"snapshots","id":"2","target":"site"}"#);
            assert_eq!(listed["code"], code, "{listed}");
        }
        // pledge's no says nothing about the server
        assert_eq!(client.request_of("targets")["result"]["targets"], json!([{"name": "site", "open": false}]));
        pledge.says(Err(Without::NoBackup));
        let backup =
            accepted(&client.ask(r#"{"schema_version":1,"type":"backup","id":"3","source":"home","target":"site"}"#));
        let backup = client.wait_finished(&backup);
        assert_eq!((&backup["outcome"], &backup["cause"]), (&json!("failed"), &json!("no-backup")));
        let made = accepted(&client.ask(r#"{"schema_version":1,"type":"reprovision","id":"4","target":"site"}"#));
        let made = client.wait_finished(&made);
        assert_eq!((&made["outcome"], &made["cause"]), (&json!("failed"), &json!("no-backup")));
        assert!(!root.join("support/repository-password").exists());

        pledge.says(Ok(answer()));
        let first = client.request_of("target.from-site")["result"].clone();
        let password = std::fs::read_to_string(root.join("support/repository-password")).unwrap();
        assert_eq!(first, json!({"target": "site", "password": password.trim_end()}));
        assert_eq!(client.request_of("target.from-site")["result"], json!({"target": "site"}));
        // a request that tries to carry a value of a target is no request of this protocol
        let carried = client.ask(r#"{"schema_version":1,"type":"target.from-site","id":"5","host":"h"}"#);
        assert_eq!(carried["code"], "bad-request");
    }

    #[test]
    fn a_second_writing_job_on_a_repository_is_busy_and_names_the_job_that_holds_it() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let first = accepted(&client.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        let busy = client.backup("2", "a");
        assert_eq!((busy["type"].clone(), busy["code"].clone()), ("error".into(), "busy".into()));
        assert_eq!(busy["job"], first.as_str());
        // another repository is free, and this one is again once its job has finished
        let other = accepted(&client.backup("3", "b"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&first);
        client.wait_finished(&other);
        let again = accepted(&client.backup("4", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&again);
    }

    #[test]
    fn a_subscriber_sees_the_whole_job_at_each_step_and_the_pairs_health_after_its_ledger_entry() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let sub = client.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["jobs","health"]}"#);
        let seq = sub["result"]["seq"].as_u64().unwrap();
        let reply = client.backup("1", "a");
        assert_eq!(reply["type"], "answer");
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        let (mut steps, mut seqs) = (Vec::new(), Vec::new());
        loop {
            let event = client.next();
            if event["topic"] == "health" {
                // the entry is in the ledger before the event that says so
                assert!(w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).is_some());
                steps.push(format!("health:{}", event["pair"]["level"].as_str().unwrap()));
            } else {
                let job = &event["job"];
                steps.push(job["state"].as_str().unwrap().to_owned());
                if job["state"] == "finished" {
                    assert_eq!(job["outcome"], "ok");
                    assert_eq!(
                        (job["bytes"].clone(), job["files"].clone(), job["snapshot"].clone()),
                        (10.into(), 2.into(), "abc".into())
                    );
                    seqs.push(event["seq"].as_u64().unwrap());
                    break;
                }
            }
            seqs.push(event["seq"].as_u64().unwrap());
        }
        assert_eq!(steps, ["queued", "running", "health:ok", "finished"]);
        assert!(seqs[0] > seq && seqs.windows(2).all(|w| w[1] == w[0] + 1), "{seq} {seqs:?}");
        assert_eq!(markers(&w), 0);
    }

    #[test]
    fn a_cancel_before_the_engine_starts_stores_nothing_leaves_the_ledger_alone_and_frees_the_repository() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let plan = Plan::Backup(Pair::new("home", "a"));
        let job = w.daemon.accept_job(&plan, None).unwrap();
        let cancelled = client.cancel(&job);
        assert_eq!(cancelled["result"]["job"]["state"], "cancelling", "{cancelled}");
        w.daemon.spawn_job(&job, plan);
        let done = client.wait_finished(&job);
        assert_eq!(done["outcome"], "cancelled");
        assert!(done.get("cancel_late").is_none() && done.get("snapshot").is_none(), "{done}");
        assert!(w.entered.try_recv().is_err(), "the engine was started");
        assert!(w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).is_none());
        assert_eq!(markers(&w), 0);
        let next = accepted(&client.backup("2", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&next);
    }

    #[test]
    fn a_cancel_after_the_engine_started_ends_with_the_real_outcome_the_ledger_updated_and_cancel_late() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let job = accepted(&client.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        let cancelled = client.cancel(&job);
        assert_eq!(cancelled["result"]["job"]["state"], "cancelling");
        w.go.send(Ok(summary())).unwrap();
        let done = client.wait_finished(&job);
        assert_eq!((done["outcome"].clone(), done["cancel_late"].clone()), ("ok".into(), true.into()));
        assert!(w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).is_some());
        // a cancel of a finished job answers with its finished state; an unknown job is not found
        assert_eq!(client.cancel(&job)["result"]["job"]["state"], "finished");
        assert_eq!(client.cancel("j-nothing")["code"], "not-found");
    }

    #[test]
    fn a_job_goes_on_when_its_connection_closes_and_a_failure_is_recorded_as_its_outcome() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let job = accepted(&client.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.daemon.unregister(client.conn);
        drop(client);
        w.go.send(Err(())).unwrap();
        let mut other = Client::new(&w.daemon);
        let done = other.wait_finished(&job);
        assert_eq!(done["outcome"], "not-run");
        let entry = *w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).unwrap();
        assert_eq!(entry.last_outcome, Some(p_reserve_core::Outcome::NotRun));
    }

    fn without_access() -> SnapshotMachine {
        SnapshotMachine { access: Some(Access::Missing), ..SnapshotMachine::system() }
    }

    #[test]
    fn a_daemons_backup_without_full_disk_access_does_not_start_and_the_ledger_names_why() {
        let mut w = world();
        // The real runner on a machine without the grant: it stops before the repository, which is not there.
        Arc::get_mut(&mut w.daemon).unwrap().runner = Arc::new(Engine { machine: without_access });
        let mut client = Client::new(&w.daemon);
        let job = accepted(&client.backup("1", "a"));
        assert_eq!(client.wait_finished(&job)["outcome"], "failed");
        let entry = *w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).unwrap();
        assert_eq!(entry.last_cause, Some(p_reserve_core::Cause::NoFileAccess));
    }

    #[test]
    fn attach_gives_the_present_state_then_only_the_events_of_that_job() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let one = accepted(&client.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        let attached = client.ask(&format!(r#"{{"schema_version":1,"type":"attach","id":"t","job":"{one}"}}"#));
        assert_eq!(attached["result"]["job"]["state"], "running", "{attached}");
        assert_eq!(client.ask(r#"{"schema_version":1,"type":"attach","id":"t","job":"j-none"}"#)["code"], "not-found");
        let two = accepted(&client.backup("2", "b"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        w.go.send(Ok(summary())).unwrap();
        // events of `one` only, ending with its finish
        loop {
            let event = client.next();
            if event["type"] == "answer" {
                continue;
            }
            assert_eq!(event["job"]["job"], one.as_str(), "{event}");
            if event["job"]["state"] == "finished" {
                break;
            }
        }
        client.wait_finished(&two);
    }

    #[test]
    fn a_job_that_is_asked_for_but_cannot_be_done_is_refused_at_once() {
        let none = world_with(false, Reading::Free);
        let mut client = Client::new(&none.daemon);
        assert!(!none.daemon.can.contains(&"backup"));
        assert_eq!(client.backup("1", "a")["code"], "unsupported");
        let w = world();
        let mut client = Client::new(&w.daemon);
        assert_eq!(
            client.ask(r#"{"schema_version":1,"type":"backup","id":"1","source":"home","target":"nope"}"#)["code"],
            "not-found"
        );
        assert_eq!(
            client.ask(r#"{"schema_version":1,"type":"reprovision","id":"1","target":"nope"}"#)["code"],
            "not-found"
        );
        w.daemon.stop();
        assert_eq!(client.backup("2", "a")["code"], "shutting-down");
    }

    #[test]
    fn where_reading_needs_the_persons_yes_no_request_hands_a_peer_a_repositorys_contents() {
        // What the record names, written out here and not taken from the gate: a name the gate loses must show.
        const NAMED: [&str; 7] = ["ls", "stat", "find", "read", "restore", "check", "verify"];
        assert!(NAMED.iter().all(|kind| proto::CONTENTS.contains(kind)), "{:?}", proto::CONTENTS);
        // a Mac whose person says no, asked for everything that reads or restores contents, built or not
        let (w, person) = world_asking(DEADLINE);
        person.say(Some(false));
        let mut client = Client::new(&w.daemon);
        for kind in NAMED {
            let reply = client.ask(&contents(kind));
            assert!(matches!(reply["code"].as_str(), Some("refused" | "unsupported")), "{kind}: {reply}");
        }
        assert_eq!(person.prompts(), 5, "what is built asks; what is not built asks nothing");
        assert_eq!(client.request_of("jobs")["result"]["jobs"], json!([]), "a job was made without a yes");
        assert_eq!(client.request_of("target.from-site")["code"], "unsupported");
        assert_eq!(w.reads.opens.load(Ordering::SeqCst), 0, "a repository was opened for contents");
        // the list of snapshots is the configuration's own and is served without a question
        let listed = client.ask(r#"{"schema_version":1,"type":"snapshots","id":"2","target":"a"}"#);
        assert_eq!(listed["result"]["snapshots"], json!([]), "{listed}");
        assert_eq!(person.prompts(), 5);

        // a system nobody has judged: there is no question to ask, so nothing that would need one is served
        let w = world_with(true, Reading::Never);
        let mut client = Client::new(&w.daemon);
        for kind in NAMED {
            assert_eq!(client.ask(&contents(kind))["code"], "unsupported", "{kind}");
        }
        assert!(!w.daemon.can.contains(&"browse") && !w.daemon.can.contains(&"restore"));
        assert_eq!(w.reads.opens.load(Ordering::SeqCst), 0);
    }

    /// A restore of `/f` of the latest snapshot of target `a` into `destination`.
    fn restore_to(destination: &std::path::Path) -> String {
        json!({"schema_version": 1, "type": "restore", "id": "r", "target": "a", "snapshot": "latest",
            "paths": ["/f"], "destination": destination.to_str().unwrap()})
        .to_string()
    }

    #[test]
    fn a_restore_is_a_job_under_the_yes_and_is_told_nothing_about_the_disk_before_it() {
        let (w, person) = world_asking(DEADLINE);
        person.say(Some(false));
        let mut client = Client::new(&w.daemon);
        // a destination that is there and one that is not get the same no: the disk is looked at after the yes only
        let taken = w.root.join("taken");
        std::fs::write(&taken, "mine").unwrap();
        for destination in [taken.clone(), w.root.join("free")] {
            let refused = client.ask(&restore_to(&destination));
            assert_eq!((refused["code"].clone(), refused["reason"].clone()), ("refused".into(), "declined".into()));
        }
        assert_eq!(w.reads.opens.load(Ordering::SeqCst), 0);
        assert_eq!(client.request_of("jobs")["result"]["jobs"], json!([]));
        person.say(Some(true));
        let refused = client.ask(&restore_to(&taken));
        assert_eq!(refused["reason"], "destination-exists", "{refused}");
        let job = accepted(&client.ask(&restore_to(&w.root.join("free"))));
        let done = client.wait_finished(&job);
        assert_eq!((done["kind"].clone(), done["outcome"].clone()), ("restore".into(), "ok".into()), "{done}");
        assert_eq!((done["files"].clone(), done["bytes"].clone()), (1.into(), 2.into()));
        // what every client sees of the job names no path of the snapshot or of the disk
        let shown = done.to_string();
        assert!(!shown.contains("free") && !shown.contains("/f"), "{shown}");
        assert_eq!(markers(&w), 0);
    }

    #[test]
    fn restores_write_one_at_a_time_from_the_open_repository_and_go_on_without_their_connection() {
        let w = world();
        let (stands, go) = w.reads.hold_restores();
        let mut client = Client::new(&w.daemon);
        assert_eq!(client.ask(&ls("1", "latest", None, 500))["type"], "answer");
        let first = accepted(&client.ask(&restore_to(&w.root.join("one"))));
        stands.recv_timeout(HANG_GUARD).unwrap();
        let turns = turns(&w);
        let second = accepted(&client.ask(&restore_to(&w.root.join("one"))));
        waits(&turns, &second);
        assert_eq!(client.job(&second)["state"], "queued", "two restores write at once");
        // a read is served beside them, from the one open repository; a backup of the target is not held off
        assert_eq!(client.ask(&ls("2", "latest", None, 500))["type"], "answer");
        let backup = accepted(&client.backup("b", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&backup);
        assert_eq!(w.reads.opens.load(Ordering::SeqCst), 1);
        // the connection that asked closes: both jobs go on, and the repository stays open for the one that writes
        w.daemon.unregister(client.conn);
        let mut other = Client::new(&w.daemon);
        assert_eq!(open_of(&mut other)["open"], true);
        go.send(()).unwrap();
        stands.recv_timeout(HANG_GUARD).unwrap();
        go.send(()).unwrap();
        assert_eq!(other.wait_finished(&first)["outcome"], "ok");
        for _ in 0..2 {
            stands.recv_timeout(HANG_GUARD).unwrap();
            go.send(()).unwrap();
        }
        assert_eq!(other.wait_finished(&second)["outcome"], "ok");
        // nobody reads any more
        assert_eq!(open_of(&mut other)["open"], false);
    }

    #[test]
    fn a_cancelled_restore_writes_no_file_unless_the_writing_has_begun() {
        let w = world();
        let (stands, go) = w.reads.hold_restores();
        let mut client = Client::new(&w.daemon);
        // while the engine works out what to write: honoured
        let planning = accepted(&client.ask(&restore_to(&w.root.join("one"))));
        stands.recv_timeout(HANG_GUARD).unwrap();
        // one that waits its turn ends at once, without the engine
        let waiting = accepted(&client.ask(&restore_to(&w.root.join("two"))));
        assert_eq!(client.cancel(&waiting)["result"]["job"]["state"], "cancelling");
        assert_eq!(client.wait_finished(&waiting)["outcome"], "cancelled");
        client.cancel(&planning);
        go.send(()).unwrap();
        let done = client.wait_finished(&planning);
        assert_eq!(done["outcome"], "cancelled", "{done}");
        assert!(done.get("cancel_late").is_none() && stands.try_recv().is_err(), "{done}");
        // once the writing has begun: the real outcome, and the job says the cancel was late
        let writing = accepted(&client.ask(&restore_to(&w.root.join("three"))));
        stands.recv_timeout(HANG_GUARD).unwrap();
        go.send(()).unwrap();
        stands.recv_timeout(HANG_GUARD).unwrap();
        client.cancel(&writing);
        go.send(()).unwrap();
        let done = client.wait_finished(&writing);
        assert_eq!((done["outcome"].clone(), done["cancel_late"].clone()), ("ok".into(), true.into()), "{done}");
    }

    /// A request of the protocol page of each kind that hands out contents.
    fn contents(kind: &str) -> String {
        match kind {
            "ls" => ls("1", "latest", None, 500),
            "read" => json!({"schema_version": 1, "type": "read", "id": "1", "target": "a", "snapshot": "latest",
                "path": "/f", "offset": 0, "length": 1})
            .to_string(),
            "restore" => json!({"schema_version": 1, "type": "restore", "id": "1", "target": "a",
                "snapshot": "latest", "paths": ["/f"], "destination": "/tmp/out"})
            .to_string(),
            "check" | "verify" => json!({"schema_version": 1, "type": kind, "id": "1", "target": "a"}).to_string(),
            other => json!({"schema_version": 1, "type": other, "id": "1"}).to_string(),
        }
    }

    #[test]
    fn a_yes_serves_the_connection_it_was_given_to_for_half_an_hour_and_no_other() {
        let (w, person) = world_asking(DEADLINE);
        person.say(Some(true));
        let mut one = Client::new(&w.daemon);
        assert_eq!(one.ask(&contents("ls"))["type"], "answer");
        assert_eq!(one.ask(&contents("read"))["type"], "answer");
        assert_eq!(person.prompts(), 1);
        let mut two = Client::new(&w.daemon);
        assert_eq!(two.ask(&contents("ls"))["type"], "answer");
        assert_eq!(person.prompts(), 2, "another connection has its own yes to get");
        // the yes made half an hour old
        let old = Yes::given(Instant::now(), SystemTime::now() - YES_LASTS);
        w.daemon.lock().conns.get_mut(&one.conn).unwrap().yes = Some(old);
        person.say(Some(false));
        let refused = one.ask(&contents("ls"));
        assert_eq!((refused["code"].clone(), refused["reason"].clone()), ("refused".into(), "declined".into()));
        assert_eq!(person.prompts(), 3);
    }

    #[test]
    fn a_front_end_can_end_the_question_with_a_no_and_nothing_it_sends_ends_it_with_a_yes() {
        let (w, person) = world_asking(DEADLINE);
        let mut watching = Client::new(&w.daemon);
        watching.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["questions"]}"#);
        let mut asker = Client::of(&w.daemon, QUEUE, Some("/opt/two\nlines"));
        assert_eq!(asker.next()["type"], "hello");
        let before = SystemTime::now();
        asker.say(&ls("1", "latest", None, 500));
        asker.say(&ls("2", "latest", None, 500));
        let open = watching.next()["question"].clone();
        assert_eq!((open["asks"].clone(), open["targets"].clone()), ("browse".into(), json!(["a", "b"])), "{open}");
        assert!(open["deadline"].as_u64().unwrap() >= unix(before + DEADLINE) && open.get("closed").is_none());
        let id = open["question"].as_str().unwrap().to_owned();

        // another front end: it sees the question, has no request that says yes, and its own read waits its turn
        let mut other = Client::new(&w.daemon);
        let status = other.ask(r#"{"schema_version":1,"type":"status","id":"1"}"#);
        assert_eq!(status["result"]["questions"], json!([open]), "{status}");
        for kind in ["approve", "answer", "yes"] {
            assert_eq!(other.request_of(kind)["reason"], "unknown-type", "{kind}");
        }
        let wrong = r#"{"schema_version":1,"type":"decline","id":"d","question":"q-0-9"}"#;
        assert_eq!(other.ask(wrong)["code"], "not-found");
        let with_a_yes = json!({"schema_version": 1, "type": "decline", "id": "d", "question": id, "yes": true});
        assert_eq!(other.ask(&with_a_yes.to_string())["code"], "bad-request");
        let turns = turns(&w);
        other.say(&ls("3", "latest", None, 500));
        // the question is told before its prompt is put on the screen
        wait_until("no prompt came on the screen", || person.prompts() > 0);
        waits(&turns, &format!("conn {}", other.conn));
        assert!(asker.out.try_recv().is_err() && other.out.try_recv().is_err(), "served without a yes");
        assert_eq!((person.prompts(), w.reads.opens.load(Ordering::SeqCst)), (1, 0), "one question at a time");
        // what the prompt says: the targets, and the program in the escape form
        assert_eq!(
            person.asked.lock().unwrap()[0],
            r"show and restore files in the backups of a, b (asked by the program /opt/two\u{a}lines)"
        );

        let declined =
            other.ask(&json!({"schema_version": 1, "type": "decline", "id": "d", "question": id}).to_string());
        assert_eq!(declined["result"]["question"]["closed"], "declined", "{declined}");
        // both requests that were waiting end, with one question for the two of them
        for request in ["1", "2"] {
            let reply = asker.next();
            assert_eq!((reply["id"].clone(), reply["code"].clone()), (request.into(), "refused".into()), "{reply}");
        }
        let closed = watching.next()["question"].clone();
        assert_eq!((closed["question"].clone(), closed["closed"].clone()), (id.into(), "declined".into()));
        // now the other connection's question, which ends with that connection
        let second = watching.next()["question"].clone();
        assert!(second.get("closed").is_none(), "{second}");
        w.daemon.unregister(other.conn);
        assert_eq!(watching.next()["question"]["closed"], "connection-closed");
        wait_until("a prompt stayed on the screen", || person.taken_off.load(Ordering::SeqCst) >= 2);
        assert_eq!((person.prompts(), w.reads.opens.load(Ordering::SeqCst)), (2, 0));

        // where nothing is asked there is nothing to decline or to follow
        let free = world();
        let mut client = Client::new(&free.daemon);
        assert_eq!(client.ask(wrong)["code"], "unsupported");
        let followed = client.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["questions"]}"#);
        assert_eq!((followed["code"].clone(), followed["reason"].clone()), ("unsupported".into(), "topic".into()));
        assert!(!free.daemon.can.contains(&"questions"));
    }

    #[test]
    fn a_question_nobody_answers_ends_refused_at_its_deadline_and_leaves_the_screen() {
        let (w, person) = world_asking(DEADLINE);
        let mut client = Client::new(&w.daemon);
        client.say(&contents("ls"));
        wait_until("no prompt came on the screen", || person.prompts() > 0);
        // the deadline passes, by the daemon's clock for it
        *w.daemon.question_clock.lock().unwrap() += DEADLINE;
        let refused = client.next();
        assert_eq!((refused["code"].clone(), refused["reason"].clone()), ("refused".into(), "timed-out".into()));
        assert_eq!(person.taken_off.load(Ordering::SeqCst), 1);
        assert_eq!(client.ask(r#"{"schema_version":1,"type":"status","id":"1"}"#)["result"]["questions"], json!([]));
        // the next request asks anew
        person.say(Some(true));
        assert_eq!(client.ask(&contents("ls"))["type"], "answer");
        assert_eq!(person.prompts(), 2);
    }

    fn ls(id: &str, snapshot: &str, cursor: Option<&str>, limit: u64) -> String {
        let mut line = json!({"schema_version": 1, "type": "ls", "id": id, "target": "a", "snapshot": snapshot,
            "path": "/", "limit": limit});
        if let Some(cursor) = cursor {
            line["cursor"] = json!(cursor);
        }
        line.to_string()
    }

    fn open_of(client: &mut Client) -> Value {
        client.ask(r#"{"schema_version":1,"type":"targets","id":"t"}"#)["result"]["targets"][0].clone()
    }

    #[test]
    fn a_repository_is_opened_once_held_while_a_connection_that_read_it_is_there_and_then_closed() {
        let w = world();
        let mut one = Client::new(&w.daemon);
        let mut two = Client::new(&w.daemon);
        let mut watching = Client::new(&w.daemon);
        watching.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["targets"]}"#);
        assert_eq!(one.ask(&ls("1", "latest", None, 500))["type"], "answer");
        assert_eq!(two.ask(&ls("2", "latest", None, 500))["type"], "answer");
        assert_eq!(one.ask(&ls("3", "latest", None, 500))["type"], "answer");
        assert_eq!(w.reads.opens.load(Ordering::SeqCst), 1);
        assert_eq!(watching.next()["target"], json!({"name": "a", "open": true, "reachable": true}));
        w.daemon.unregister(one.conn);
        assert_eq!(open_of(&mut two)["open"], true);
        w.daemon.unregister(two.conn);
        assert_eq!(watching.next()["target"], json!({"name": "a", "open": false, "reachable": true}));
        // nothing holds it: the daemon's own pointer and the test's are the only ones left
        assert_eq!(Arc::strong_count(&w.reads), 2);
    }

    #[test]
    fn a_read_that_fails_on_a_changed_index_reopens_the_repository_once_and_reports_a_second_failure() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let read = r#"{"schema_version":1,"type":"read","id":"r","target":"a","snapshot":"latest","path":"/f","offset":0,"length":9}"#;
        let counts = || (w.reads.opens.load(Ordering::SeqCst), w.reads.asked.load(Ordering::SeqCst));
        w.reads.stale.store(true, Ordering::SeqCst);
        w.reads.failures.store(1, Ordering::SeqCst);
        let answered = client.ask(read);
        assert_eq!((answered["result"]["data"].clone(), answered["result"]["size"].clone()), ("aGk=".into(), 2.into()));
        assert_eq!(counts(), (2, 2));
        w.reads.failures.store(9, Ordering::SeqCst);
        assert_eq!(client.ask(read)["code"], "failed");
        assert_eq!(counts(), (3, 4), "one reopen and one more try, no more");
        // an index that has not changed: reopening would load the same one, so the failure is reported at once
        w.reads.stale.store(false, Ordering::SeqCst);
        assert_eq!(client.ask(read)["code"], "failed");
        assert_eq!(counts(), (3, 5));
    }

    #[test]
    fn a_long_directory_comes_in_pages_that_fit_a_message_and_hold_every_entry_once() {
        let w = world();
        // names of four bytes a character, as long as a record shows: 500 of them do not fit one message
        let name = |i: usize| format!("{i:04}{}", "\u{1f600}".repeat(1000)).into_bytes();
        *w.reads.entries.lock().unwrap() =
            (0..700).map(|i| Node { name: name(i), kind: NodeKind::File, size: 1, mtime: None }).collect();
        let mut client = Client::new(&w.daemon);
        let (mut cursor, mut names, mut pages) = (None::<String>, Vec::new(), 0);
        loop {
            let reply = client.ask(&ls("1", "latest", cursor.as_deref(), 500));
            assert_eq!(reply["type"], "answer", "{}", reply["code"]);
            let entries = reply["result"]["entries"].as_array().unwrap();
            assert!(!entries.is_empty() && entries.len() <= 500);
            names.extend(entries.iter().map(|e| e["name"].as_str().unwrap()[..4].to_owned()));
            pages += 1;
            match reply["result"]["next"].as_str() {
                Some(next) => cursor = Some(next.to_owned()),
                None => break,
            }
        }
        assert!(pages > 2, "{pages} pages: the size of a message did not cut a page of 500");
        assert_eq!(names, (0..700).map(|i| format!("{i:04}")).collect::<Vec<_>>());
        // a cursor goes with the snapshot it was given for
        let other = client.ask(&ls("2", "abc", cursor.as_deref(), 500));
        assert_eq!((other["code"].clone(), other["reason"].clone()), ("bad-request".into(), "cursor".into()));
    }

    #[test]
    fn a_line_before_hello_is_refused_and_a_second_hello_too() {
        let w = world();
        let mut raw = Client::with_queue(&w.daemon, QUEUE);
        assert_eq!(raw.next()["type"], "hello");
        let again = raw.ask(r#"{"schema_version":1,"type":"hello","client":"test"}"#);
        assert_eq!((again["code"].clone(), again["reason"].clone()), ("bad-request".into(), "hello-again".into()));
        // a connection that never said hello
        let (tx, out) = sync_channel(QUEUE);
        let conn = w.daemon.register(tx, None, None).unwrap();
        let mut session = Session::default();
        w.daemon.handle_line(conn, &mut session, br#"{"schema_version":1,"type":"status","id":"1"}"#);
        let reply: Value = serde_json::from_slice(&out.recv_timeout(HANG_GUARD).unwrap()).unwrap();
        assert_eq!((reply["code"].clone(), reply["reason"].clone()), ("bad-request".into(), "hello-first".into()));
        // a hello of another version is unsupported and ends the connection
        let mut other = Session::default();
        w.daemon.handle_line(conn, &mut other, br#"{"schema_version":2,"type":"hello","client":"x"}"#);
        let reply: Value = serde_json::from_slice(&out.recv_timeout(HANG_GUARD).unwrap()).unwrap();
        assert_eq!(reply["code"], "unsupported");
        assert!(other.close);
    }

    #[test]
    fn status_says_what_the_daemon_can_do_the_health_of_the_pairs_the_jobs_and_the_event_number() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let status = client.ask(r#"{"schema_version":1,"type":"status","id":"1"}"#)["result"].clone();
        assert_eq!(
            status["can"],
            json!(["jobs", "backup", "reprovision", "prune", "browse", "restore", "check", "verify"])
        );
        assert_eq!(status["health"]["pairs"].as_array().unwrap().len(), 2);
        assert_eq!(
            (status["health"]["level"].clone(), status["health"]["exit_code"].clone()),
            ("critical".into(), 2.into())
        );
        assert_eq!(status["targets"], json!([{"name": "a", "open": false}, {"name": "b", "open": false}]));
        assert_eq!(status["sources"][0]["name"], "home");
        assert_eq!((status["seq"].clone(), status["jobs"].clone()), (0.into(), json!([])));
        let health = client.ask(r#"{"schema_version":1,"type":"health","id":"2"}"#)["result"].clone();
        assert_eq!(health, status["health"]);
    }

    /// A Mac whose person gives the grant after the first look.
    fn granted_after_the_first_look() -> SnapshotMachine {
        static LOOKS: AtomicUsize = AtomicUsize::new(0);
        let access = if LOOKS.fetch_add(1, Ordering::SeqCst) == 0 { Access::Missing } else { Access::Granted };
        SnapshotMachine { access: Some(access), ..SnapshotMachine::system() }
    }

    fn without_such_a_grant() -> SnapshotMachine {
        SnapshotMachine { access: None, ..SnapshotMachine::system() }
    }

    #[test]
    fn status_asks_for_file_access_each_time_and_leaves_it_out_where_there_is_no_such_grant() {
        let mut w = world();
        Arc::get_mut(&mut w.daemon).unwrap().runner = Arc::new(Engine { machine: granted_after_the_first_look });
        let mut client = Client::new(&w.daemon);
        assert_eq!(client.request_of("status")["result"]["file_access"], "missing");
        assert_eq!(client.request_of("status")["result"]["file_access"], "granted");
        assert_eq!(client.request_of("health")["result"].get("file_access"), None);

        let mut w = world();
        Arc::get_mut(&mut w.daemon).unwrap().runner = Arc::new(Engine { machine: without_such_a_grant });
        let status = Client::new(&w.daemon).request_of("status");
        assert!(status["result"]["can"].is_array(), "{status}");
        assert_eq!(status["result"].get("file_access"), None);
    }

    #[test]
    fn a_client_that_does_not_read_is_dropped_and_the_others_and_the_jobs_are_not_held_up() {
        let w = world();
        let mut slow = Client::with_queue(&w.daemon, 1);
        // the hello fills its queue of one; a subscription that then gets events is dropped, not waited for
        slow.say(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["jobs"]}"#);
        let mut fast = Client::new(&w.daemon);
        let job = accepted(&fast.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        fast.wait_finished(&job);
        assert!(w.daemon.lock().conns.contains_key(&fast.conn));
        assert!(!w.daemon.lock().conns.contains_key(&slow.conn));
    }

    #[test]
    fn only_the_last_hundred_finished_jobs_are_kept() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let first = accepted(&client.backup("0", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&first);
        let mut last = first.clone();
        for i in 1..=RECENT_JOBS {
            last = accepted(&client.backup(&i.to_string(), "a"));
            w.entered.recv_timeout(HANG_GUARD).unwrap();
            w.go.send(Ok(summary())).unwrap();
            client.wait_finished(&last);
        }
        let jobs = client.ask(r#"{"schema_version":1,"type":"jobs","id":"j"}"#)["result"]["jobs"].clone();
        assert_eq!(jobs.as_array().unwrap().len(), RECENT_JOBS);
        assert_eq!(jobs[RECENT_JOBS - 1]["job"], last.as_str());
        assert_eq!(
            client.ask(&format!(r#"{{"schema_version":1,"type":"job","id":"j","job":"{first}"}}"#))["code"],
            "not-found"
        );
    }

    #[test]
    fn a_reprovision_is_a_job_that_names_what_it_found_and_records_no_run() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        let reply = client.ask(r#"{"schema_version":1,"type":"reprovision","id":"1","target":"a"}"#);
        let job = accepted(&reply);
        let done = client.wait_finished(&job);
        assert_eq!((done["outcome"].clone(), done["repository"].clone()), ("ok".into(), "initialised".into()));
        assert!(w.daemon.books.load().unwrap().entry(&Pair::new("home", "a")).is_none());
        assert_eq!(markers(&w), 0);
    }

    const HOUR: Duration = Duration::from_secs(3600);

    fn policy() -> Policy {
        Policy {
            every: 24 * HOUR,
            max_age: 48 * HOUR,
            idle_for: Some(Duration::from_secs(600)),
            external_power: true,
            network: false,
            reachable: false,
        }
    }

    /// A daemon with a schedule over the pairs `home -> a` and `home -> b`, on a machine that is quiet and on power.
    fn scheduled() -> (World, Arc<Machine>) {
        let machine = Arc::new(Machine::default());
        *machine.0.lock().unwrap() = Fixed { idle: Some(HOUR), external_power: Some(true), network: Some(true) };
        (world_scheduled((policy(), Arc::clone(&machine))), machine)
    }

    fn schedule_of(client: &mut Client) -> Value {
        client.ask(r#"{"schema_version":1,"type":"status","id":"s"}"#)["result"]["schedule"]["pairs"].clone()
    }

    fn last(w: &World, target: &str) -> Option<Outcome> {
        w.daemon.books.load().unwrap().entry(&Pair::new("home", target)).and_then(|e| e.last_outcome)
    }

    /// Let `n` backups that are in the engine end, and wait until no job is left: a scheduled one that stored is
    /// followed by jobs of its own, which hold the repository until they end.
    fn finish_jobs(w: &World, client: &mut Client, n: usize, how: Result<(), ()>) {
        for _ in 0..n {
            w.entered.recv_timeout(HANG_GUARD).expect("a backup in the engine");
        }
        for _ in 0..n {
            w.go.send(how.map(|()| summary())).unwrap();
        }
        all_ended(client);
    }

    /// As [`scheduled`], with one pair, `home -> a`, and a retention on its target.
    fn kept() -> (World, Arc<Machine>) {
        let (mut w, machine) = scheduled();
        let config = Arc::make_mut(Arc::get_mut(&mut w.daemon).unwrap().config.get_mut().unwrap());
        config.pair.truncate(1);
        config.target[0].retention = Some(crate::config::RetentionConfig {
            keep_last: Some(p_reserve_core::engine::Keep::Count(3)),
            ..Default::default()
        });
        (w, machine)
    }

    fn jobs_of(client: &mut Client) -> Vec<Value> {
        let reply = client.ask(r#"{"schema_version":1,"type":"jobs","id":"j"}"#);
        reply["result"]["jobs"].as_array().unwrap().clone()
    }

    /// The jobs once none is left to run: a job is put on the list before the one it follows is seen to have ended.
    fn all_ended(client: &mut Client) -> Vec<Value> {
        until("the end of every job", || {
            Some(jobs_of(client)).filter(|jobs| jobs.iter().all(|job| job["state"] == "finished"))
        })
    }

    /// Let the schedule start the pair's backup `days` from now, let it store, and give the jobs that came of it.
    fn a_scheduled_backup(w: &World, client: &mut Client, days: u32) -> Vec<Value> {
        let before = jobs_of(client).len();
        w.daemon.tick(SystemTime::now() + days * 24 * HOUR);
        w.entered.recv_timeout(HANG_GUARD).expect("the schedule starts the backup");
        w.go.send(Ok(summary())).unwrap();
        all_ended(client).split_off(before)
    }

    /// Kind, outcome and cause of each job.
    fn ends(jobs: &[Value]) -> Vec<(String, String, String)> {
        let word = |job: &Value, member: &str| job[member].as_str().unwrap_or("").to_owned();
        jobs.iter().map(|job| (word(job, "kind"), word(job, "outcome"), word(job, "cause"))).collect()
    }

    /// The last prune of target `a` is on record as one that ended `days` days ago (the ledger takes the clock of the
    /// day, which a test does not move).
    fn age_the_prune(w: &World, days: u32) {
        let then = SystemTime::now() - days * 24 * HOUR;
        w.daemon.books.maintained("a", Maintenance::Prune, MaintenanceResult::Ok, None, then).unwrap();
    }

    fn end(kind: &str, outcome: &str, cause: &str) -> (String, String, String) {
        (kind.to_owned(), outcome.to_owned(), cause.to_owned())
    }

    fn maintain(client: &mut Client, kind: &str, target: &str) -> Value {
        client.ask(&format!(r#"{{"schema_version":1,"type":"{kind}","id":"m","target":"{target}"}}"#))
    }

    #[test]
    fn what_keeps_a_repository_in_order_follows_a_scheduled_backup_and_no_requested_one() {
        let (w, _machine) = kept();
        let mut client = Client::new(&w.daemon);
        let asked = accepted(&client.backup("1", "a"));
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&asked);
        assert_eq!(all_ended(&mut client).len(), 1, "a requested backup is followed by nothing");

        let jobs = a_scheduled_backup(&w, &mut client, 2);
        // the restore test finds no snapshot in this repository: a failure, and so it is due again
        assert_eq!(
            ends(&jobs),
            [
                end("backup", "ok", ""),
                end("check", "ok", ""),
                end("prune", "ok", ""),
                end("verify", "failed", "no-snapshot"),
            ]
        );
        assert_eq!((jobs[2]["forgotten"].clone(), jobs[2]["kept"].clone()), (1.into(), 3.into()));
        assert_eq!(markers(&w), 0);
        // neither the check nor the retention is due again so soon: a prune is, at most, every 24 hours
        let jobs = a_scheduled_backup(&w, &mut client, 4);
        let kinds: Vec<_> = jobs.iter().map(|job| job["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["backup", "verify"]);
        // a day on, it is
        age_the_prune(&w, 2);
        let jobs = a_scheduled_backup(&w, &mut client, 6);
        let kinds: Vec<_> = jobs.iter().map(|job| job["kind"].as_str().unwrap()).collect();
        assert_eq!(kinds, ["backup", "prune", "verify"]);
        // a failure is a warning of the target, which the backup after it does not lift
        let health = client.request_of("health")["result"].clone();
        assert_eq!((health["level"].clone(), health["exit_code"].clone()), ("warning".into(), 1.into()), "{health}");
        assert_eq!(health["targets"][0]["reasons"], json!(["verify-failed"]), "{health}");
        assert_eq!(health["targets"][0]["verify"]["cause"], "no-snapshot", "{health}");
    }

    #[test]
    fn a_failed_check_holds_the_automatic_prune() {
        let (w, machine) = kept();
        *w.reads.damage.lock().unwrap() = vec!["a pack is damaged".to_owned()];
        let mut client = Client::new(&w.daemon);
        let jobs = a_scheduled_backup(&w, &mut client, 2);
        assert_eq!(ends(&jobs)[1..3], [end("check", "failed", "not-sound"), end("prune", "not-run", "check-failed")]);
        assert_eq!(*w.reads.kept_in_order.lock().unwrap(), ["check"], "nothing was pruned");
        let ledger = w.daemon.books.load().unwrap();
        let prune = ledger.maintenance("a", Maintenance::Prune).unwrap();
        assert_eq!(prune.cause, Some(MaintenanceCause::CHECK_FAILED));

        // a person's prune is not held
        let asked = accepted(&maintain(&mut client, "prune", "a"));
        assert_eq!(client.wait_finished(&asked)["outcome"], "ok");

        // a check that finds it sound lifts the hold
        w.reads.damage.lock().unwrap().clear();
        age_the_prune(&w, 2);
        let jobs = a_scheduled_backup(&w, &mut client, 4);
        assert_eq!(ends(&jobs)[1..3], [end("check", "ok", ""), end("prune", "ok", "")]);

        // A check of a command beside the daemon that never ended is a failed one. The check that follows this backup
        // is held, and the repository is sound: only the interrupted one can hold the prune.
        let job = Job {
            id: "check-1".to_owned(),
            kind: JobKind::Check,
            pairs: Vec::new(),
            target: Some("a".to_owned()),
            started: SystemTime::now() + Duration::from_secs(1),
        };
        drop(w.daemon.books.begin(&job).unwrap());
        age_the_prune(&w, 2);
        w.reads.kept_in_order.lock().unwrap().clear();
        let before = jobs_of(&mut client).len();
        w.daemon.tick(SystemTime::now() + 6 * 24 * HOUR);
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        machine.0.lock().unwrap().external_power = Some(false);
        w.go.send(Ok(summary())).unwrap();
        let jobs = all_ended(&mut client).split_off(before);
        assert_eq!(ends(&jobs)[1..3], [end("check", "not-run", "on-battery"), end("prune", "not-run", "check-failed")]);
        assert!(w.reads.kept_in_order.lock().unwrap().is_empty());
    }

    #[test]
    fn a_maintenance_cause_is_a_word_from_a_fixed_list() {
        let (w, _machine) = kept();
        *w.reads.damage.lock().unwrap() = vec!["tree of /home/a/diary.txt is missing".to_owned()];
        let mut client = Client::new(&w.daemon);
        client.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["jobs","health"]}"#);
        let asked = accepted(&maintain(&mut client, "check", "a"));
        let mut told = String::new();
        loop {
            let message = client.next();
            told.push_str(&message.to_string());
            if message["job"]["state"] == "finished" {
                break;
            }
        }
        let done = client.wait_finished(&asked);
        assert_eq!((done["cause"].clone(), done["errors"].clone()), ("not-sound".into(), 1.into()), "{done}");
        for request in ["status", "health"] {
            told.push_str(&client.request_of(request).to_string());
        }
        told.push_str(&std::fs::read_to_string(w.root.join("state/ledger.prom")).unwrap());
        assert!(told.contains("not-sound") && !told.contains("diary"), "{told}");
    }

    #[test]
    fn a_hold_keeps_a_job_that_follows_a_backup_from_running() {
        let (w, machine) = kept();
        let mut client = Client::new(&w.daemon);
        w.daemon.tick(SystemTime::now() + 48 * HOUR);
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        // the mains go while the backup runs
        machine.0.lock().unwrap().external_power = Some(false);
        w.go.send(Ok(summary())).unwrap();
        let jobs = all_ended(&mut client);
        let held = |kind| end(kind, "not-run", "on-battery");
        assert_eq!(ends(&jobs)[1..], [held("check"), held("prune"), held("verify")]);
        assert!(w.reads.kept_in_order.lock().unwrap().is_empty());
        assert_eq!(markers(&w), 0);
        assert_eq!(client.request_of("health")["result"]["targets"][0]["level"], "ok", "a skip is no warning");
    }

    #[test]
    fn the_schedule_starts_what_is_due_and_leaves_a_fresh_pair_alone() {
        let (w, _machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        assert!(w.daemon.can.contains(&"schedule"));
        let now = SystemTime::now();
        w.daemon.tick(now);
        assert_eq!(schedule_of(&mut client)[0]["state"], "running");
        finish_jobs(&w, &mut client, 2, Ok(()));
        w.daemon.tick(now + HOUR);
        let pairs = schedule_of(&mut client);
        assert_eq!((pairs[0]["state"].clone(), pairs[1]["state"].clone()), ("later".into(), "later".into()));
        assert!(w.entered.try_recv().is_err());
        w.daemon.tick(now + 25 * HOUR);
        let pairs = schedule_of(&mut client);
        assert_eq!((pairs[0]["state"].clone(), pairs[1]["state"].clone()), ("running".into(), "running".into()));
        finish_jobs(&w, &mut client, 2, Ok(()));
    }

    #[test]
    fn a_held_run_is_deferred_with_its_reasons_and_runs_when_they_are_gone() {
        let (w, machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        client.ask(r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["schedule"]}"#);
        machine.0.lock().unwrap().external_power = None;
        w.daemon.tick(SystemTime::now());
        let event = client.next();
        assert_eq!(event["topic"], "schedule", "{event}");
        assert_eq!(event["schedule"]["pairs"][0]["holds"], json!(["power-unknown"]), "{event}");
        assert!(w.entered.try_recv().is_err(), "a held run started");
        assert_eq!((last(&w, "a"), last(&w, "b")), (Some(Outcome::Deferred), Some(Outcome::Deferred)));
        assert_eq!(markers(&w), 0);
        machine.0.lock().unwrap().external_power = Some(true);
        w.daemon.tick(SystemTime::now());
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        w.go.send(Ok(summary())).unwrap();
    }

    #[test]
    fn a_job_for_the_pair_counts_as_its_run_and_another_holding_the_repository_defers_it() {
        let (w, _machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        let asked = accepted(&client.backup("1", "a"));
        let reply = client.ask(r#"{"schema_version":1,"type":"reprovision","id":"2","target":"b"}"#);
        client.wait_finished(&accepted(&reply));
        // a reprovision that is still running holds `b`'s repository
        let held = w.daemon.accept_job(&Plan::Reprovision("b".into()), None).unwrap();
        w.daemon.tick(SystemTime::now());
        let pairs = schedule_of(&mut client);
        assert_eq!(pairs[0]["state"], "running", "{pairs}");
        assert_eq!(pairs[1]["holds"], json!(["busy"]), "{pairs}");
        assert_eq!((last(&w, "a"), last(&w, "b")), (None, Some(Outcome::Deferred)));
        w.daemon.finish(&held, Finish::failed());
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
        client.wait_finished(&asked);
        w.daemon.tick(SystemTime::now());
        w.entered.recv_timeout(HANG_GUARD).unwrap();
        w.go.send(Ok(summary())).unwrap();
    }

    #[test]
    fn a_backup_of_a_command_beside_the_daemon_counts_as_the_pairs_run() {
        let (w, _machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        let job = Job {
            id: "run-1".to_owned(),
            kind: JobKind::Backup,
            pairs: ["a", "b"].map(|t| Pair::new("home", t)).into(),
            target: None,
            started: SystemTime::now(),
        };
        let marker = w.daemon.books.begin(&job).unwrap();
        w.daemon.tick(SystemTime::now());
        assert_eq!(schedule_of(&mut client)[0]["state"], "running");
        assert!(w.entered.try_recv().is_err(), "a second backup was started");
        assert_eq!(last(&w, "a"), None);
        marker.end().unwrap();
    }

    #[test]
    fn a_job_that_stored_nothing_or_was_cancelled_is_not_started_again_at_once() {
        let (w, _machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        w.daemon.tick(SystemTime::now());
        finish_jobs(&w, &mut client, 2, Err(()));
        w.daemon.tick(SystemTime::now());
        assert_eq!(schedule_of(&mut client)[0]["state"], "later");
        assert!(w.entered.try_recv().is_err());
        // cancelled before the engine: no ledger entry says so, the daemon remembers it
        let (w, _machine) = scheduled();
        let mut client = Client::new(&w.daemon);
        for target in ["a", "b"] {
            let plan = Plan::Backup(Pair::new("home", target));
            let job = w.daemon.accept_job(&plan, None).unwrap();
            client.cancel(&job);
            w.daemon.spawn_job(&job, plan);
            client.wait_finished(&job);
        }
        w.daemon.tick(SystemTime::now());
        assert_eq!(schedule_of(&mut client)[1]["state"], "later");
        assert!(w.entered.try_recv().is_err());
    }

    #[test]
    fn a_daemon_without_a_schedule_offers_none() {
        let w = world();
        let mut client = Client::new(&w.daemon);
        w.daemon.tick(SystemTime::now());
        let status = client.ask(r#"{"schema_version":1,"type":"status","id":"1"}"#)["result"].clone();
        assert!(status.get("schedule").is_none() && !w.daemon.can.contains(&"schedule"), "{status}");
        let refused = client.ask(r#"{"schema_version":1,"type":"subscribe","id":"2","topics":["schedule"]}"#);
        assert_eq!((refused["code"].clone(), refused["reason"].clone()), ("unsupported".into(), "topic".into()));
        assert!(w.entered.try_recv().is_err());
    }

    /// A Mac's daemon over a home of its own: `home` has `Work`, `Documents/Notes` and preserve's own state directory,
    /// the sources are the default's (`home`) or those a file declares.
    struct MacWorld {
        root: std::path::PathBuf,
        home: std::path::PathBuf,
        daemon: Arc<Daemon>,
        /// What pledge says of the site: a test changes it.
        pledge: crate::site::model::Model,
        _w: World,
    }

    fn mac_world(file: Option<&str>) -> MacWorld {
        mac_world_of(file, crate::site::model::answer())
    }

    fn mac_world_of(file: Option<&str>, site_says: crate::site::Answer) -> MacWorld {
        use crate::site::model::Model;

        let w = world();
        let root = w.root.clone();
        let home = root.join("Users/kim");
        for dir in ["Work", "Documents/Notes", "Library/Application Support/p-reserve"] {
            std::fs::create_dir_all(home.join(dir)).unwrap();
        }
        let state = home.join("Library/Application Support/p-reserve");
        std::fs::set_permissions(&state, std::os::unix::fs::PermissionsExt::from_mode(0o700)).unwrap();
        let pledge = Model::new(Ok(site_says));
        let mac = pledge.mac_at(Some(&home), &state, &root.join("agent.sock"));
        let absent = root.join("absent.toml");
        let config = match file {
            None => Config::for_daemon(None, &absent, &mac).unwrap(),
            Some(text) => {
                let path = root.join("p-reserve.toml");
                std::fs::write(&path, text.replace("HOME", home.to_str().unwrap())).unwrap();
                std::fs::set_permissions(&path, std::os::unix::fs::PermissionsExt::from_mode(0o600)).unwrap();
                Config::load(&path, &mac).unwrap().unwrap()
            }
        };
        let choices = crate::choices::Choices::of(&config).unwrap();
        let books = crate::write::open_books(&config, None).ok().unwrap();
        let (entered_tx, _entered) = channel();
        let (_go, go_rx) = channel();
        let runner =
            Gated { entered: Mutex::new(entered_tx), go: Mutex::new(go_rx), reads: Arc::new(Reads::default()) };
        let daemon = Daemon::new(config, books, Arc::new(runner), true, Reading::Free).with_choices(choices);
        let policy = daemon.config().policy().unwrap().unwrap();
        let daemon = daemon.with_schedule(policy, Arc::new(Machine::default()));
        MacWorld { root, home, daemon: Arc::new(daemon), pledge, _w: w }
    }

    impl Client {
        fn change(&mut self, kind: &str, members: Value) -> Value {
            let mut line = json!({"schema_version": 1, "type": kind, "id": "c"});
            line.as_object_mut().unwrap().extend(members.as_object().unwrap().clone());
            self.ask(&line.to_string())
        }

        fn settings(&mut self) -> Value {
            self.request_of("status")["result"]["settings"].clone()
        }
    }

    #[test]
    fn a_part_set_in_the_file_or_bound_by_the_site_is_not_changed_over_the_socket() {
        let m = mac_world(Some(
            "[[source]]\nname = \"mine\"\npath = \"HOME/Work\"\n[[pair]]\nsource = \"mine\"\ntarget = \"site\"\n\
             [schedule]\nevery = \"2h\"\n[site.retention]\nkeep_daily = 7\n",
        ));
        let mut client = Client::new(&m.daemon);
        let before = client.settings();
        assert_eq!(before["sources"]["from"], "file");
        let base = before["sources"]["revision"].clone();
        let path = m.home.join("Documents").display().to_string();
        for (kind, members) in [
            ("sources.add", json!({"name": "docs", "path": path, "base": base})),
            ("sources.remove", json!({"name": "mine", "base": base})),
            ("sources.reset", json!({"base": base})),
        ] {
            let refused = client.change(kind, members);
            assert_eq!((&refused["code"], &refused["reason"]), (&json!("refused"), &json!("set-in-file")), "{kind}");
        }
        // the schedule and the retention the file declares are as little the socket's
        assert_eq!(
            (before["schedule"]["from"].clone(), before["retention"]["from"].clone()),
            ("file".into(), "file".into())
        );
        assert_eq!(before["retention"]["rules"], json!({"keep_daily": 7}));
        let (schedule, retention) = (before["schedule"]["revision"].clone(), before["retention"]["revision"].clone());
        let set = json!({"every": 3600, "max_age": 7200, "idle_for": 0, "external_power": false, "base": schedule});
        for (kind, members) in [
            ("schedule.set", set),
            ("schedule.reset", json!({"base": schedule})),
            ("retention.set", json!({"rules": {"keep_daily": 3}, "base": retention})),
            ("retention.reset", json!({"base": retention})),
        ] {
            let refused = client.change(kind, members);
            assert_eq!((&refused["code"], &refused["reason"]), (&json!("refused"), &json!("set-in-file")), "{kind}");
        }
        assert_eq!(client.settings(), before);
        assert!(!m.home.join("Library/Application Support/p-reserve/choices.json").exists());
        // the site binds the retention, which it sets in the bundle: over the file's and the person's
        let mut says = crate::site::model::answer();
        says.retention = crate::site::SiteRetention::Binds(crate::config::RetentionConfig {
            keep_monthly: Some(p_reserve_core::engine::Keep::Count(6)),
            ..Default::default()
        });
        let m = mac_world_of(Some("[site.retention]\nkeep_daily = 7\n"), says);
        let mut client = Client::new(&m.daemon);
        let seen = client.settings();
        assert_eq!(
            (seen["retention"]["from"].clone(), seen["retention"]["rules"].clone()),
            ("site".into(), json!({"keep_monthly": 6}))
        );
        for (kind, members) in [
            ("retention.set", json!({"rules": {"keep_daily": 3}, "base": seen["retention"]["revision"]})),
            ("retention.reset", json!({"base": seen["retention"]["revision"]})),
        ] {
            let refused = client.change(kind, members);
            assert_eq!((&refused["code"], &refused["reason"]), (&json!("refused"), &json!("site-binds")), "{kind}");
        }
        assert_eq!(client.settings()["retention"], seen["retention"]);
        // and where the daemon is no Mac's, none of the requests is served
        let w = world();
        let mut host = Client::new(&w.daemon);
        assert_eq!(host.change("sources.reset", json!({"base": "x"}))["code"], "unsupported");
        assert_eq!(host.change("excludes.reset", json!({"base": "x"}))["code"], "unsupported");
        assert!(!w.daemon.can.contains(&"settings"));
        assert_eq!(host.change("schedule.reset", json!({"base": "x"}))["code"], "unsupported");
        assert_eq!(host.change("retention.reset", json!({"base": "x"}))["code"], "unsupported");
        assert_eq!(host.change("retention.preview", json!({"rules": {"keep_daily": 3}}))["code"], "unsupported");
    }

    #[test]
    fn a_schedule_past_the_sites_freshness_is_refused_and_a_lower_limit_clamps_it() {
        let m = mac_world(None);
        let mut client = Client::new(&m.daemon);
        let seen = client.settings();
        assert_eq!(seen["schedule"]["from"], "default");
        assert_eq!(seen["bounds"]["max_age_max"], 26 * 3600);
        let base = seen["schedule"]["revision"].clone();
        let set = |client: &mut Client, every: u64, max_age: u64, idle_for: u64, base: &Value| {
            let members =
                json!({"every": every, "max_age": max_age, "idle_for": idle_for, "external_power": true, "base": base});
            client.change("schedule.set", members)
        };
        // too often, past the site's 26 hours, shorter than `every`, a quiet moment too long: each by its member
        for (every, max_age, idle_for, member) in [
            (600, 7200, 0, "every"),
            (86_401, 90_000, 0, "every"),
            (900, 26 * 3600 + 1, 0, "max_age"),
            (7200, 3600, 0, "max_age"),
            (900, 3600, 1801, "idle_for"),
        ] {
            let refused = set(&mut client, every, max_age, idle_for, &base);
            assert_eq!(
                (&refused["reason"], &refused["member"]),
                (&json!("out-of-bounds"), &json!(member)),
                "{refused}"
            );
        }
        assert_eq!(client.settings()["schedule"], seen["schedule"]);
        // one of the limits themselves is taken, and the schedule goes by it at once
        let set_one = set(&mut client, 10_800, 14_400, 0, &base);
        assert_eq!(set_one["result"]["schedule"]["from"], "person", "{set_one}");
        assert_eq!(set_one["result"]["schedule"]["clamped"], false);
        let status = client.request_of("status")["result"].clone();
        assert_eq!(
            (status["schedule"]["every"].clone(), status["schedule"]["max_age"].clone()),
            (10_800.into(), 14_400.into())
        );
        // a bundle that now sets a lower limit: the daemon uses the limit, the person's values stay, and it says so
        let mut says = crate::site::model::answer();
        says.limits = crate::site::Limits::of_hours(2, 72);
        m.pledge.says(Ok(says));
        let status = client.request_of("status")["result"].clone();
        let schedule = &status["settings"]["schedule"];
        assert_eq!(
            (&schedule["every"], &schedule["max_age"], &schedule["clamped"]),
            (&json!(10_800), &json!(14_400), &json!(true))
        );
        assert_eq!(status["settings"]["bounds"]["max_age_max"], 7200);
        assert_eq!(
            (status["schedule"]["every"].clone(), status["schedule"]["max_age"].clone()),
            (7200.into(), 7200.into())
        );
        // and a person's set is judged by the limit now: 3 hours is past it
        let base = schedule["revision"].clone();
        let refused = set(&mut client, 7200, 10_800, 0, &base);
        assert_eq!((&refused["reason"], &refused["member"]), (&json!("out-of-bounds"), &json!("max_age")), "{refused}");
        let reset = client.change("schedule.reset", json!({"base": base}));
        assert_eq!(reset["result"]["schedule"]["from"], "default", "{reset}");
        let kept = m.home.join("Library/Application Support/p-reserve/choices.json");
        assert!(!kept.exists(), "a choice taken back leaves no file");
    }

    #[test]
    fn an_exclude_line_a_backup_would_refuse_is_refused_when_set() {
        let m = mac_world(None);
        let mut client = Client::new(&m.daemon);
        let file = m.home.join(".backup_excludes");
        let base = client.settings()["excludes"]["revision"].clone();
        for (lines, line) in [
            (json!(["Downloads", "!keep"]), 2),
            (json!(["[a"]), 1),
            (json!(["ok", "ok", "two\nlines"]), 3),
            (json!(["a\tb"]), 1),
        ] {
            let refused = client.change("excludes.set", json!({"lines": lines, "base": base}));
            assert_eq!((&refused["reason"], &refused["line"]), (&json!("excludes-line"), &json!(line)), "{lines}");
            assert!(!file.exists(), "a refused line is written nowhere: {lines}");
        }
        // a list a backup takes is the person's file, as it was sent, and the default list no longer applies
        let set = client.change("excludes.set", json!({"lines": ["# mine", "", "Secrets"], "base": base}));
        assert_eq!(set["result"]["excludes"]["lines"], json!(["# mine", "", "Secrets"]), "{set}");
        assert_eq!(std::fs::read_to_string(&file).unwrap(), "# mine\n\nSecrets\n");
        assert_eq!(std::os::unix::fs::MetadataExt::mode(&std::fs::metadata(&file).unwrap()) & 0o777, 0o600);
        let site = m.daemon.mac.as_ref().unwrap().site.clone();
        let own = site.excludes_file();
        let listed = p_reserve_core::leave_out::list(&m.home.join("Work"), &[], own.as_deref()).unwrap();
        assert_eq!(listed, ["Secrets"]);
    }

    #[test]
    fn a_change_on_a_stale_revision_is_refused() {
        let m = mac_world(None);
        let mut client = Client::new(&m.daemon);
        let seen = client.settings();
        let (sources, excludes) = (seen["sources"]["revision"].clone(), seen["excludes"]["revision"].clone());
        // another front end, or a hand edit, came first
        std::fs::write(m.home.join(".backup_excludes"), "Mine\n").unwrap();
        std::fs::set_permissions(m.home.join(".backup_excludes"), std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        let stale = client.change("excludes.set", json!({"lines": ["Other"], "base": excludes}));
        assert_eq!((&stale["code"], &stale["reason"]), (&json!("refused"), &json!("changed")));
        assert_eq!(stale["settings"]["excludes"]["lines"], json!(["Mine"]));
        let path = m.home.join("Work").display().to_string();
        let added = client.change("sources.add", json!({"name": "work", "path": path, "base": sources}));
        assert_eq!(added["result"]["sources"]["list"].as_array().unwrap().len(), 2, "{added}");
        let again = client.change("sources.add", json!({"name": "work2", "path": path, "base": sources}));
        assert_eq!(
            (&again["reason"], again["settings"]["sources"]["from"].clone()),
            (&json!("changed"), json!("person"))
        );
        assert_eq!(std::fs::read_to_string(m.home.join(".backup_excludes")).unwrap(), "Mine\n");
    }

    #[test]
    fn every_change_reaches_every_subscriber_whole() {
        let m = mac_world(None);
        let (mut one, mut two) = (Client::new(&m.daemon), Client::new(&m.daemon));
        let topics = r#"{"schema_version":1,"type":"subscribe","id":"s","topics":["settings"]}"#;
        assert_eq!(one.ask(topics)["type"], "answer");
        assert_eq!(two.ask(topics)["type"], "answer");
        let seen = one.settings();
        let path = m.home.join("Work").display().to_string();
        let added =
            one.change("sources.add", json!({"name": "work", "path": path, "base": seen["sources"]["revision"]}));
        assert_eq!(added["type"], "answer", "{added}");
        let (told_one, told_two) = (one.next(), two.next());
        assert_eq!((told_one["topic"].clone(), told_one["settings"].clone()), ("settings".into(), two.settings()));
        assert_eq!(told_two["settings"], told_one["settings"]);
        assert_eq!(told_two["settings"]["sources"]["list"].as_array().unwrap().len(), 2);
        // a hand edit of the excludes file is told at the next look, to both, whole
        std::fs::write(m.home.join(".backup_excludes"), "Mine\n[a\n").unwrap();
        std::fs::set_permissions(m.home.join(".backup_excludes"), std::os::unix::fs::PermissionsExt::from_mode(0o600))
            .unwrap();
        one.say(r#"{"schema_version":1,"type":"status","id":"1"}"#);
        // the event comes before the answer whose `seq` covers it
        let (told_one, told_two) = (one.next(), two.next());
        let status = one.next();
        assert_eq!(status["result"]["settings"]["excludes"]["refused"], json!({"reason": "open-class", "line": 2}));
        assert_eq!(told_one["settings"], status["result"]["settings"]);
        assert_eq!(told_two["settings"], told_one["settings"]);
        // a change that changes nothing says nothing: the next look finds what was told
        assert!(one.out.try_recv().is_err() && two.out.try_recv().is_err());
        one.request_of("status");
        assert!(two.out.try_recv().is_err());
    }

    #[test]
    fn no_path_inside_the_always_left_out_list_becomes_a_source() {
        let m = mac_world(None);
        let mut client = Client::new(&m.daemon);
        let base = client.settings()["sources"]["revision"].clone();
        let at = |path: &std::path::Path| path.display().to_string();
        let state = m.home.join("Library/Application Support/p-reserve");
        std::fs::create_dir_all(state.join("inner")).unwrap();
        std::os::unix::fs::symlink(&state, m.home.join("Work/sneaky")).unwrap();
        // preserve's own state directory, what lies in it and a link to it: none is ever a source, whatever the list
        for path in [at(&state), at(&state.join("inner")), at(&m.home.join("Work/sneaky"))] {
            let refused = client.change("sources.add", json!({"name": "kept", "path": path, "base": base}));
            assert_eq!(refused["reason"], "always-left-out", "{path} {refused}");
        }
        let one = client.change("sources.add", json!({"name": "work", "path": at(&m.home.join("Work")), "base": base}));
        assert_eq!(one["result"]["sources"]["list"].as_array().unwrap().len(), 2, "{one}");
        let base = one["result"]["sources"]["revision"].clone();
        let inside =
            client.change("sources.add", json!({"name": "in", "path": at(&m.home.join("Work/x")), "base": base}));
        assert_eq!(inside["reason"], "not-a-directory");
        std::fs::create_dir(m.home.join("Work/x")).unwrap();
        let inside =
            client.change("sources.add", json!({"name": "in", "path": at(&m.home.join("Work/x")), "base": base}));
        assert_eq!(inside["reason"], "overlaps", "{inside}");
        let none = client.change("sources.remove", json!({"name": "home", "base": base}));
        let base = none["result"]["sources"]["revision"].clone();
        let last = client.change("sources.remove", json!({"name": "work", "base": base}));
        assert_eq!(last["reason"], "last-source", "{last}");
        // outside the home, a file, a path that is not there, a name there is
        let (outside, file) = (at(&m.root), at(&m.home.join("Work/none")));
        let refused = client.change("sources.add", json!({"name": "o", "path": outside, "base": base}));
        assert_eq!((&refused["reason"], &refused["member"]), (&json!("out-of-bounds"), &json!("path")));
        assert_eq!(
            client.change("sources.add", json!({"name": "o", "path": file, "base": base}))["reason"],
            "not-a-directory"
        );
        let documents = at(&m.home.join("Documents"));
        assert_eq!(
            client.change("sources.add", json!({"name": "work", "path": documents, "base": base}))["reason"],
            "exists"
        );
        let bad = client.change("sources.add", json!({"name": "Big", "path": documents, "base": base}));
        assert_eq!((&bad["code"], &bad["reason"]), (&json!("bad-request"), &json!("name")));
    }
}
