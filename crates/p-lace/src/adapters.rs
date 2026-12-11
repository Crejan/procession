//! The adapters (SPEC 7): which command a capability is bound to, what each described, and the one place that runs
//! them. A call is a process of its own, in its own process group, killed with the group at its time limit; standard
//! output is bounded, standard error is kept for the log and for a row that waits or differs. What a call means for the
//! register is decided elsewhere (`acts`); nothing here reads or writes it.
//!
//! The processes run on a small runtime of this registry's own, so that the core stays synchronous and may be called
//! from any thread, inside another runtime or not.

use std::collections::{BTreeMap, BTreeSet};
use std::os::fd::AsFd;
use std::pin::{Pin, pin};
use std::process::Stdio;
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock, PoisonError, mpsc};
use std::time::{Duration, Instant};

use nix::errno::Errno;
use nix::sys::signal::{Signal, killpg};
use nix::unistd::Pid;
use p_lace_adapter::{
    Call, Describe, EXIT_DONE, EXIT_REFUSED, EXIT_UNREACHABLE, EventName, MAX_STDOUT, Schemas, StatusReply, Verb,
    read_describe, read_message, read_status,
};
use serde_json::{Map, Value};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt};
use tokio::process::Command;
use tokio::runtime::Runtime;
use tokio::sync::{Semaphore, watch};
use tokio::task::JoinHandle;

use crate::config::AdapterConfig;

/// Most bytes of an adapter's standard error that are kept.
pub const MAX_STDERR: usize = 64 * 1024;
/// How long a read waits for `status` calls before it shows `unknown`; the call goes on and a later read has it.
// ASSUMED (SPEC 7.3 names no limit for a read): a page must not hang as long as an adapter's time limit.
pub const STATUS_WAIT: Duration = Duration::from_secs(5);
/// How long a pipe that a finished adapter left open is read before the pipe is cut and the group is killed.
const PIPE_GRACE: Duration = Duration::from_millis(500);
/// Most bytes read from a pipe after its cut: more than a pipe holds unless someone with privileges widened it (Linux
/// `fs.pipe-max-size`), so all that was in it is read, and a writer that goes on does not hold the call.
const MAX_AT_THE_CUT: usize = 1024 * 1024;

/// How a call ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// Exit 0, with standard output (not yet read).
    Done(Vec<u8>),
    /// Exit 1, with the adapter's reason.
    Refused(String),
    /// Exit 2: the adapter cannot reach its target now.
    Unreachable(String),
    /// Anything else: why, in place's words.
    Failed(String),
}

/// A call that ran: how it ended, and its standard error.
#[derive(Debug, Clone)]
pub struct Ran {
    /// The end.
    pub outcome: Outcome,
    /// Standard error, escaped.
    pub stderr: String,
}

fn failed(why: impl Into<String>) -> Ran {
    Ran { outcome: Outcome::Failed(why.into()), stderr: String::new() }
}

#[derive(Debug, Clone)]
struct Definition {
    command: Vec<String>,
    timeout: Duration,
    config: Map<String, Value>,
}

impl From<&AdapterConfig> for Definition {
    fn from(a: &AdapterConfig) -> Self {
        Definition {
            command: a.command.clone(),
            timeout: a.timeout.0.unsigned_abs(),
            config: a.config.clone().into_iter().collect(),
        }
    }
}

/// A description that was read and checked.
#[derive(Debug)]
pub struct Described {
    /// What the adapter offers.
    pub describe: Describe,
    /// Its compiled schemas.
    pub schemas: Schemas,
}

/// What is known of an adapter.
#[derive(Debug, Clone)]
pub enum Known {
    /// Described.
    Ready(Arc<Described>),
    /// Not described: not yet, or the description failed. Its actions are not offered.
    Broken {
        /// Why, in place's words.
        why: String,
        /// The standard error of the failed `describe`.
        stderr: String,
    },
}

#[derive(Debug)]
struct Entry {
    /// `None`: a name without a command (a core built from a policy alone).
    definition: Option<Definition>,
    known: Known,
}

fn undescribed(definition: Option<Definition>) -> Entry {
    Entry { definition, known: Known::Broken { why: "not described yet".to_owned(), stderr: String::new() } }
}

/// A `status` call: resource, capability and its input.
type Key = (String, String, Vec<u8>);
/// What a `status` call answered, when and to what input.
type Answered = (Instant, Vec<u8>, Option<StatusReply>);

#[derive(Debug, Default)]
struct State {
    adapters: BTreeMap<String, Entry>,
    /// By (resource, capability).
    status: BTreeMap<(String, String), Answered>,
    /// `status` calls under way.
    asking: BTreeSet<Key>,
    /// (adapter, resource) pairs an `act` or a `reconcile` is running for.
    busy: BTreeSet<(String, String)>,
}

/// The wait for a limit to pass.
type Passing = Pin<Box<dyn Future<Output = ()> + Send>>;

/// How the time of a call's limits passes: by the machine's clock, but where a test passes it itself.
#[derive(Clone)]
pub struct Timer(Arc<dyn Fn(Duration) -> Passing + Send + Sync>);

impl Timer {
    /// A timer whose `passed(limit)` ends when `limit` has passed.
    pub fn new(passed: impl Fn(Duration) -> Passing + Send + Sync + 'static) -> Self {
        Self(Arc::new(passed))
    }
}

impl Default for Timer {
    fn default() -> Self {
        Self::new(|limit| Box::pin(tokio::time::sleep(limit)))
    }
}

impl std::fmt::Debug for Timer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Timer")
    }
}

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    changed: Condvar,
    status_slots: Semaphore,
    stop: watch::Sender<bool>,
    timer: Timer,
    /// Where a unit test holds the readers of a call's pipes back: a runtime that runs only when the test says so.
    #[cfg(test)]
    readers: Option<tokio::runtime::Handle>,
}

impl Shared {
    /// Starts a reader of one of a call's pipes, beside the call.
    fn start_reader<T: Send + 'static>(&self, reader: impl Future<Output = T> + Send + 'static) -> JoinHandle<T> {
        #[cfg(test)]
        if let Some(held) = &self.readers {
            return held.spawn(reader);
        }
        tokio::spawn(reader)
    }

    fn lock(&self) -> MutexGuard<'_, State> {
        // Every change of the state is one insert or remove: a panic elsewhere leaves it whole.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// The adapters of a server.
#[derive(Debug)]
pub struct Adapters {
    shared: Arc<Shared>,
    runtime: OnceLock<Option<Runtime>>,
    status_ttl: Duration,
    parallel: usize,
    retries: u32,
    status_wait: Duration,
}

impl Drop for Adapters {
    fn drop(&mut self) {
        // The last owner may be inside another runtime, where a runtime must not be waited for.
        if let Some(Some(rt)) = self.runtime.take() {
            rt.shutdown_background();
        }
    }
}

/// Holds an (adapter, resource) pair: an `act` and a `reconcile` of one resource never run at once.
#[derive(Debug)]
pub struct Turn<'a> {
    adapters: &'a Adapters,
    pair: (String, String),
}

impl Drop for Turn<'_> {
    fn drop(&mut self) {
        self.adapters.shared.lock().busy.remove(&self.pair);
        self.adapters.shared.changed.notify_all();
    }
}

impl Adapters {
    fn with(entries: BTreeMap<String, Entry>, parallel: u32, retries: u32, status_ttl: Duration) -> Self {
        let parallel = usize::try_from(parallel).unwrap_or(1).clamp(1, 64);
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State { adapters: entries, ..State::default() }),
                changed: Condvar::new(),
                status_slots: Semaphore::new(parallel),
                stop: watch::channel(false).0,
                timer: Timer::default(),
                #[cfg(test)]
                readers: None,
            }),
            runtime: OnceLock::new(),
            status_ttl,
            parallel,
            retries: retries.max(1),
            status_wait: STATUS_WAIT,
        }
    }

    /// The same adapters, with the limits of their calls passing by `timer` and a read waiting `status_wait` for
    /// `status`. Only before the first call: a server keeps the machine's clock and [`STATUS_WAIT`].
    #[must_use]
    pub fn with_waits(mut self, timer: Timer, status_wait: Duration) -> Self {
        if let Some(shared) = Arc::get_mut(&mut self.shared) {
            shared.timer = timer;
        }
        self.status_wait = status_wait;
        self
    }

    /// How long a read waits for `status` calls.
    #[must_use]
    pub fn status_wait(&self) -> Duration {
        self.status_wait
    }

    /// Adapters known by name only: a resource may list them, nothing can be run.
    #[must_use]
    pub fn named<'a>(names: impl IntoIterator<Item = &'a String>) -> Self {
        let entries = names.into_iter().map(|n| (n.clone(), undescribed(None))).collect();
        Self::with(entries, 8, 5, Duration::from_secs(15))
    }

    /// The adapters of the configuration, not yet described ([`Adapters::describe_all`]).
    #[must_use]
    pub fn new(config: &BTreeMap<String, AdapterConfig>, parallel: u32, retries: u32, status_ttl: Duration) -> Self {
        let entries = config.iter().map(|(n, a)| (n.clone(), undescribed(Some(a.into())))).collect();
        Self::with(entries, parallel, retries, status_ttl)
    }

    /// Tries of a reconcile before `status` is asked whether the target matches.
    #[must_use]
    pub fn retries(&self) -> u32 {
        self.retries
    }

    /// Most calls of one kind at once.
    #[must_use]
    pub fn parallel(&self) -> usize {
        self.parallel
    }

    /// The names, in order.
    #[must_use]
    pub fn names(&self) -> Vec<String> {
        self.shared.lock().adapters.keys().cloned().collect()
    }

    /// Whether `name` is a configured adapter.
    #[must_use]
    pub fn configured(&self, name: &str) -> bool {
        self.shared.lock().adapters.contains_key(name)
    }

    /// Whether `name` has a command, so that it can be described.
    #[must_use]
    pub fn runnable(&self, name: &str) -> bool {
        self.shared.lock().adapters.get(name).is_some_and(|e| e.definition.is_some())
    }

    /// What is known of `name`; `None` if it is not configured.
    #[must_use]
    pub fn known(&self, name: &str) -> Option<Known> {
        self.shared.lock().adapters.get(name).map(|e| e.known.clone())
    }

    /// The description of `name`, if it has one.
    #[must_use]
    pub fn described(&self, name: &str) -> Option<Arc<Described>> {
        match self.known(name)? {
            Known::Ready(d) => Some(d),
            Known::Broken { .. } => None,
        }
    }

    /// Whether `name` may want `event`: `None` while it is not described.
    #[must_use]
    pub fn wants(&self, name: &str, event: EventName) -> Option<bool> {
        self.described(name).map(|d| d.describe.events.contains(&event))
    }

    /// Replace the configured adapters (SIGHUP); every one is to be described again.
    pub fn reload(&self, config: &BTreeMap<String, AdapterConfig>) {
        let mut state = self.shared.lock();
        state.adapters = config.iter().map(|(n, a)| (n.clone(), undescribed(Some(a.into())))).collect();
        state.status.clear();
    }

    fn runtime(&self) -> Option<&Runtime> {
        self.runtime
            .get_or_init(|| {
                tokio::runtime::Builder::new_multi_thread()
                    .worker_threads(2)
                    .thread_name("place-adapters")
                    .enable_all()
                    .build()
                    .ok()
            })
            .as_ref()
    }

    /// Kill what runs and start nothing more: the server stops.
    pub fn stop(&self) {
        self.shared.stop.send_replace(true);
    }

    /// Whether [`Adapters::stop`] was called.
    #[must_use]
    pub fn stopped(&self) -> bool {
        *self.shared.stop.borrow()
    }

    /// Run `describe` of every adapter at once and wait up to `wait`; what takes longer is read when it ends.
    pub fn describe_all(&self, wait: Duration) {
        let Some(rt) = self.runtime() else { return };
        let (tx, rx) = mpsc::channel::<()>();
        let definitions: Vec<(String, Definition)> = self
            .shared
            .lock()
            .adapters
            .iter()
            .filter_map(|(n, e)| e.definition.clone().map(|d| (n.clone(), d)))
            .collect();
        for (name, definition) in definitions {
            let (shared, tx) = (Arc::clone(&self.shared), tx.clone());
            rt.spawn(async move {
                let call = Call::Describe { config: definition.config.clone() };
                let ran = run(&shared, &definition, &call).await;
                let known = match ran.outcome {
                    Outcome::Done(stdout) => match read_describe(&stdout, &name) {
                        Ok((describe, schemas)) => Known::Ready(Arc::new(Described { describe, schemas })),
                        Err(w) => Known::Broken { why: format!("describe: {w}"), stderr: ran.stderr },
                    },
                    Outcome::Refused(m) | Outcome::Unreachable(m) => {
                        Known::Broken { why: format!("describe was refused: {m}"), stderr: ran.stderr }
                    }
                    Outcome::Failed(why) => {
                        Known::Broken { why: format!("describe failed: {why}"), stderr: ran.stderr }
                    }
                };
                if let Known::Broken { why, stderr } = &known {
                    tracing::warn!(adapter = %name, %why, stderr = %clip(stderr), "the adapter is broken");
                }
                if let Some(e) = shared.lock().adapters.get_mut(&name) {
                    e.known = known;
                }
                drop(tx);
            });
        }
        drop(tx);
        // Disconnected when the last task has dropped its sender.
        let _ = rx.recv_timeout(wait);
    }

    /// Run one call of `name` and wait for it. `keep_stderr`: whether standard error may be logged and kept (never
    /// for an action whose result is a secret).
    #[must_use]
    pub fn call(&self, name: &str, call: impl FnOnce(Map<String, Value>) -> Call, keep_stderr: bool) -> Ran {
        let definition = self.shared.lock().adapters.get(name).and_then(|e| e.definition.clone());
        let (Some(definition), Some(rt)) = (definition, self.runtime()) else {
            return failed("the adapter has no command");
        };
        let call = call(definition.config.clone());
        let verb = call.verb();
        let shared = Arc::clone(&self.shared);
        let (tx, rx) = mpsc::channel();
        rt.spawn(async move {
            let _ = tx.send(run(&shared, &definition, &call).await);
        });
        let mut ran = rx.recv().unwrap_or_else(|_| failed("the call was lost"));
        if !keep_stderr {
            ran.stderr = String::new();
        }
        log(name, verb, &ran);
        ran
    }

    /// Wait until no `act` and no `reconcile` of this adapter runs for this resource, and hold it.
    #[must_use]
    pub fn turn(&self, adapter: &str, resource: &str) -> Turn<'_> {
        let pair = (adapter.to_owned(), resource.to_owned());
        let mut state = self.shared.lock();
        while state.busy.contains(&pair) {
            state = self.shared.changed.wait(state).unwrap_or_else(PoisonError::into_inner);
        }
        state.busy.insert(pair.clone());
        Turn { adapters: self, pair }
    }

    /// Forget what `status` said of a resource: something was done to it.
    pub fn forget_status(&self, resource: &str) {
        self.shared.lock().status.retain(|(r, _), _| r != resource);
    }

    /// The `status` of each (resource, capability, call) asked, from the cache where it is younger than the cache time
    /// and was asked with the same input, else by a call (at most `adapter_parallel` at once), waiting up to `wait`.
    /// `None`: unknown (not answered yet, the adapter broken, or the call failed).
    #[must_use]
    pub fn status(&self, asked: Vec<(String, String, Call)>, wait: Duration) -> Vec<Option<StatusReply>> {
        let mut keys = Vec::with_capacity(asked.len());
        for (resource, capability, call) in asked {
            let definition = {
                let state = self.shared.lock();
                state.adapters.get(&capability).and_then(|e| match &e.known {
                    Known::Ready(d) => e.definition.clone().map(|def| (def, Arc::clone(d))),
                    Known::Broken { .. } => None,
                })
            };
            let Some((definition, described)) = definition else {
                keys.push(None);
                continue;
            };
            let call = with_config(call, definition.config.clone());
            let Ok(input) = call.to_input() else {
                keys.push(None);
                continue;
            };
            let key: Key = (resource, capability, input);
            keys.push(Some(key.clone()));
            let mut state = self.shared.lock();
            let fresh = state
                .status
                .get(&(key.0.clone(), key.1.clone()))
                .is_some_and(|(at, input, _)| at.elapsed() < self.status_ttl && *input == key.2);
            if fresh || state.asking.contains(&key) {
                continue;
            }
            let Some(rt) = self.runtime() else { continue };
            state.asking.insert(key.clone());
            drop(state);
            let shared = Arc::clone(&self.shared);
            rt.spawn(async move {
                let slot = shared.status_slots.acquire().await;
                let ran = run(&shared, &definition, &call).await;
                drop(slot);
                log(&key.1, Verb::Status, &ran);
                let reply = match &ran.outcome {
                    Outcome::Done(stdout) => read_status(stdout, &described.describe)
                        .map_err(|w| tracing::warn!(adapter = %key.1, resource = %key.0, why = %w, "status"))
                        .ok(),
                    _ => None,
                };
                let mut state = shared.lock();
                state.status.insert((key.0.clone(), key.1.clone()), (Instant::now(), key.2.clone(), reply));
                state.asking.remove(&key);
                drop(state);
                shared.changed.notify_all();
            });
        }
        let until = Instant::now() + wait;
        let mut state = self.shared.lock();
        while keys.iter().flatten().any(|k| state.asking.contains(k)) {
            let left = until.saturating_duration_since(Instant::now());
            if left.is_zero() {
                break;
            }
            state = self.shared.changed.wait_timeout(state, left).unwrap_or_else(PoisonError::into_inner).0;
        }
        keys.into_iter()
            .map(|k| {
                let (resource, capability, input) = k?;
                let (_, asked_with, reply) = state.status.get(&(resource, capability))?;
                if *asked_with == input { reply.clone() } else { None }
            })
            .collect()
    }
}

fn with_config(mut call: Call, with: Map<String, Value>) -> Call {
    match &mut call {
        Call::Describe { config }
        | Call::Status { config, .. }
        | Call::Act { config, .. }
        | Call::Reconcile { config, .. } => *config = with,
    }
    call
}

fn clip(s: &str) -> String {
    s.chars().take(2000).collect()
}

fn log(name: &str, verb: Verb, ran: &Ran) {
    let why = match &ran.outcome {
        Outcome::Done(_) => return,
        Outcome::Refused(_) => "refused",
        Outcome::Unreachable(_) => "cannot reach its target",
        Outcome::Failed(why) => why,
    };
    tracing::warn!(adapter = %name, verb = verb.as_str(), %why, stderr = %clip(&ran.stderr), "an adapter call");
}

/// The process group of a call: killed when the call is given up, whoever gives it up.
struct Group(Option<Pid>);

impl Group {
    fn kill(&self) {
        if let Some(leader) = self.0 {
            let _ = killpg(leader, Signal::SIGKILL);
        }
    }
}

impl Drop for Group {
    fn drop(&mut self) {
        self.kill();
    }
}

/// Keeps what of `bytes` fits in `keep`; whether there was ever more than that.
fn keep_of(into: &Mutex<(Vec<u8>, bool)>, keep: usize, bytes: &[u8]) -> bool {
    let mut got = into.lock().unwrap_or_else(PoisonError::into_inner);
    let room = keep - got.0.len();
    got.0.extend_from_slice(&bytes[..bytes.len().min(room)]);
    got.1 |= bytes.len() > room;
    got.1
}

/// Read to the end, keeping at most `keep` bytes; `over` runs once if there was more. At the `cut` it waits for nothing
/// further and takes what the pipe holds, which is everything written before. Whether the pipe ended: if not, a process
/// still holds it.
async fn drain(
    mut from: impl AsyncRead + AsFd + Unpin,
    keep: usize,
    into: Arc<Mutex<(Vec<u8>, bool)>>,
    over: impl FnOnce(),
    mut cut: watch::Receiver<bool>,
) -> bool {
    let mut chunk = [0u8; 8192];
    let mut over = Some(over);
    loop {
        tokio::select! {
            biased;
            _ = cut.changed() => break,
            read = from.read(&mut chunk) => match read {
                Ok(0) | Err(_) => return true,
                Ok(n) => {
                    if keep_of(&into, keep, &chunk[..n]) && let Some(f) = over.take() {
                        f();
                    }
                }
            },
        }
    }
    // From the descriptor itself, which does not block: what the pipe holds does not depend on what the runtime has
    // noticed of it so far.
    let mut left = MAX_AT_THE_CUT;
    while left > 0 {
        match nix::unistd::read(from.as_fd(), &mut chunk) {
            Ok(0) => return true,
            Ok(n) => {
                keep_of(&into, keep, &chunk[..n]);
                left = left.saturating_sub(n);
            }
            Err(Errno::EINTR) => {}
            Err(_) => break,
        }
    }
    false
}

fn taken(b: &Mutex<(Vec<u8>, bool)>) -> (Vec<u8>, bool) {
    std::mem::take(&mut *b.lock().unwrap_or_else(PoisonError::into_inner))
}

/// One call, start to end.
async fn run(shared: &Shared, definition: &Definition, call: &Call) -> Ran {
    let mut stop = shared.stop.subscribe();
    if *stop.borrow_and_update() {
        return failed("the server stops");
    }
    let Ok(input) = call.to_input() else { return failed("the call cannot be written") };
    let Some((program, args)) = definition.command.split_first() else { return failed("the command is empty") };
    let mut command = Command::new(program);
    command
        .args(args)
        .arg(call.verb().as_str())
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .process_group(0)
        .kill_on_drop(true);
    let mut child = match command.spawn() {
        Ok(c) => c,
        Err(e) => return failed(format!("cannot be started: {}", e.kind())),
    };
    let leader = child.id().and_then(|id| i32::try_from(id).ok()).map(Pid::from_raw);
    let mut group = Group(leader);
    let (Some(mut stdin), Some(stdout), Some(stderr)) = (child.stdin.take(), child.stdout.take(), child.stderr.take())
    else {
        return failed("the pipes are missing");
    };
    // An adapter need not read its input: a closed pipe is no failure.
    let writer = tokio::spawn(async move {
        let _ = stdin.write_all(&input).await;
        let _ = stdin.shutdown().await;
    });
    let out = Arc::new(Mutex::new((Vec::new(), false)));
    let err = Arc::new(Mutex::new((Vec::new(), false)));
    let (cut, at_the_cut) = watch::channel(false);
    let over = move || {
        if let Some(leader) = leader {
            let _ = killpg(leader, Signal::SIGKILL);
        }
    };
    let read_out = shared.start_reader(drain(stdout, MAX_STDOUT, Arc::clone(&out), over, at_the_cut.clone()));
    let read_err = shared.start_reader(drain(stderr, MAX_STDERR, Arc::clone(&err), || {}, at_the_cut));
    // The time limit and a stop are for the process: once it has ended, what is left is only to read what it wrote.
    let ended = tokio::select! {
        biased;
        status = child.wait() => Some(Ok(status)),
        () = (shared.timer.0)(definition.timeout) => Some(Err(())),
        _ = stop.changed() => None,
    };
    writer.abort();
    let status = match ended {
        Some(Ok(Ok(status))) => Ok(status),
        Some(Ok(Err(e))) => Err(format!("cannot be waited for: {}", e.kind())),
        Some(Err(())) => Err("the time limit".to_owned()),
        None => Err("the server stops".to_owned()),
    };
    if status.is_err() {
        group.kill();
        let _ = child.wait().await;
    }
    // The process is gone: all it wrote is read or in the pipes. One it left behind may hold a pipe open and has the
    // grace to close it; at the cut the readers still take all the pipes hold, however late they get to run.
    let mut both = pin!(async { tokio::join!(read_out, read_err) });
    let closed = tokio::select! {
        biased;
        closed = &mut both => closed,
        () = (shared.timer.0)(PIPE_GRACE) => {
            cut.send_replace(true);
            both.await
        }
    };
    // A pipe is still held: what holds it goes with the group, and what it writes from here on is no part of the answer.
    if !matches!(closed, (Ok(true), Ok(true))) {
        group.kill();
    }
    // The leader was waited for: its group id is no longer this call's to signal.
    group.0 = None;
    let (stdout, too_much) = taken(&out);
    let (stderr, _) = taken(&err);
    let stderr = p_ermit::text::escape_bytes(&stderr).text;
    let outcome = match status {
        Err(why) => Outcome::Failed(why),
        Ok(_) if too_much => Outcome::Failed("more than 1 MiB on standard output".to_owned()),
        Ok(status) => match status.code().and_then(|c| u8::try_from(c).ok()) {
            Some(EXIT_DONE) => Outcome::Done(stdout),
            // A crash ends many programs with 1: only an answer that says why is a refusal.
            Some(EXIT_REFUSED) => read_message(&stdout).map_or_else(
                || Outcome::Failed(format!("exit code {EXIT_REFUSED} without a message")),
                Outcome::Refused,
            ),
            Some(EXIT_UNREACHABLE) => {
                Outcome::Unreachable(read_message(&stdout).unwrap_or_else(|| "no reason given".to_owned()))
            }
            Some(code) => Outcome::Failed(format!("exit code {code}")),
            None => Outcome::Failed("ended by a signal".to_owned()),
        },
    };
    Ran { outcome, stderr }
}

#[cfg(test)]
#[path = "../tests/guard/mod.rs"]
mod guard;

#[cfg(test)]
mod tests {
    use std::task::Poll;

    use tokio::sync::Notify;

    use super::guard::{HANG_GUARD, awaited};
    use super::*;

    /// One call on a machine so busy that the readers of its pipes do not run until the adapter is gone, the grace for
    /// its pipes has passed and its time limit too.
    fn call_with_the_readers_held_back(definition: Definition) -> Ran {
        let runtime = || tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let (calls, readers) = (runtime(), runtime());
        let (grace, limit) = (Arc::new(Notify::new()), Arc::new(Notify::new()));
        let timer = {
            let (grace, limit) = (Arc::clone(&grace), Arc::clone(&limit));
            Timer::new(move |wait| {
                if wait == PIPE_GRACE {
                    grace.notify_one();
                    Box::pin(std::future::ready(()))
                } else {
                    let limit = Arc::clone(&limit);
                    Box::pin(async move { limit.notified().await })
                }
            })
        };
        let mut adapters = Adapters::with(BTreeMap::new(), 1, 1, Duration::ZERO);
        let shared = Arc::get_mut(&mut adapters.shared).unwrap();
        shared.timer = timer;
        shared.readers = Some(readers.handle().clone());
        let call = Call::Describe { config: Map::new() };
        let mut ran = pin!(run(&adapters.shared, &definition, &call));
        let early = calls.block_on(async {
            tokio::select! {
                biased;
                ran = &mut ran => Some(ran),
                () = grace.notified() => None,
            }
        });
        if let Some(ran) = early {
            return ran;
        }
        limit.notify_one();
        let once = calls.block_on(std::future::poll_fn(|cx| Poll::Ready(ran.as_mut().poll(cx))));
        match once {
            Poll::Ready(ran) => ran,
            Poll::Pending => readers.block_on(ran),
        }
    }

    #[test]
    fn an_adapters_answer_written_before_its_exit_is_read_whole_however_busy_the_machine() {
        // Small enough for any pipe, so the adapter ends although nothing reads yet.
        let answers = "printf '%032d' 7; printf why >&2";
        // The second also leaves a process behind that holds both pipes, and `alive`, which ends when it is gone.
        let leaves = format!("exec 3>\"$0\"; sleep 600 & exec 3>&-; {answers}");
        for (left_behind, script) in [(false, answers), (true, leaves.as_str())] {
            let dir = tempfile::TempDir::new().unwrap();
            let alive = dir.path().join("alive");
            assert!(std::process::Command::new("mkfifo").arg(&alive).status().unwrap().success());
            let gone = left_behind.then(|| {
                let alive = alive.clone();
                std::thread::spawn(move || std::fs::read(alive).unwrap())
            });
            let script = format!("ulimit -t 20; ulimit -f 4096; {script}");
            let command = ["/bin/sh", "-c", &script, alive.to_str().unwrap()].map(str::to_owned).to_vec();
            let definition = Definition { command, timeout: HANG_GUARD, config: Map::new() };
            let ran = awaited("the call ends", move || call_with_the_readers_held_back(definition));
            assert_eq!(ran.outcome, Outcome::Done(format!("{:032}", 7).into_bytes()), "left behind: {left_behind}");
            assert_eq!(ran.stderr, "why", "left behind: {left_behind}");
            if let Some(gone) = gone {
                awaited("the process left behind goes with the group", move || gone.join().unwrap());
            }
        }
    }
}
