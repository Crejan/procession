//! The engine of `POST /act`: from a parsed [`Request`] to its [`Reply`], with one journal line per request and an
//! in-memory record of the acts done. No socket and no runtime: the daemon calls [`Engine::act`] from a blocking
//! thread.
//!
//! In order: the person is resolved (outside the lock, the account database can block); the one lock is taken; the
//! thread's facts are read and compared with the call (`target_changed` comes before the table); the target's
//! limits, p-usher's allowed set and the online CPUs are read; the table decides; the change is applied while the
//! live value is the call's `from`; the thread's start time is read again; a done act is recorded. The lock is held
//! through the record, so two acts never interleave. Then the journal line is written.
//!
//! Journal line, one per request, values escaped by p-ermit's rule with a space written `\u{20}`:
//!
//! ```text
//! player: act call=<uuid> login=<l> uid=<u> tgid=<n> tid=<n> start_time=<n> comm=<c> knob=<k> from=<v> to=<v> result=done effective=<v>
//! ```
//!
//! A revert (`Engine::revert`) is an act like any other, from the record's `to` back to its `from`; its line has one
//! more member at the end, `revert_of=<call of the act it undoes>`.
//!
//! An administrator's act (`Engine::act_admin`, `Engine::irq_act`) has `admin=1` after `uid`, also where it was
//! refused for the person is no administrator. An act on an IRQ's affinity has `irq=<n>` in the place of `tgid`,
//! `tid`, `start_time` and `comm`. A revert is made under the authority of the act it undoes.
//!
//! `result` is `done`, `refused:<check>` or `failed:<cause>`; `uid` is `-` before the person is resolved; `effective`
//! is there whenever a value was read back. An act that may have hit a replaced or vanished thread adds a line of its
//! own before it, `player: alarm: acted on a replaced or vanished thread:` with the same fields.

use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::path::PathBuf;
use std::sync::{Mutex, PoisonError};
use std::time::SystemTime;

use p_roc::change::{Applied, Change};
use p_roc::sys::{self, Knobs};
use p_roc::{CpuSet, Root, cpus, limits, task, usher};

use crate::act::{self, Knob, Reply, Request};
use crate::authz::{AllowedCpus, Facts, Refusal, Role, TargetLimits};
use crate::config::Config;
use crate::person::{self, Accounts, Person};

/// The most acts the record keeps per uid; the oldest is dropped.
pub const RECORD_PER_UID: usize = 64;

/// The most characters of one value in a journal line, escapes counted.
const LOG_CHARS: usize = 256;

/// The message of every refusal: each comes before anything is written.
const REFUSED: &str = "refused before acting; nothing changed";

/// One done act, as the record keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Act {
    /// The call.
    pub call_id: String,
    /// The person's login.
    pub login: String,
    /// The person's uid.
    pub uid: u32,
    /// The process; 0 for an IRQ.
    pub tgid: i32,
    /// The thread; 0 for an IRQ.
    pub tid: i32,
    /// The thread's start time; 0 for an IRQ.
    pub start_time: u64,
    /// The thread's name, as the threads view shows it; `irq <n>` for an IRQ.
    pub comm: String,
    /// What was applied, with the call's `from` and `to`.
    pub change: Change,
    /// The value read back after the write, in the text form of p-roc's `Change::live`.
    pub effective: String,
    /// Whether the act was made as an administrator; its undo is too.
    pub admin: bool,
    /// When the act was done.
    pub time: SystemTime,
}

impl Act {
    /// The knob's name and its `from` and `to` in the text form of p-roc's `Change::live`.
    #[must_use]
    pub fn describe(&self) -> (&'static str, String, String) {
        match knob_of(&self.change) {
            Some(knob) => knob_text(&knob),
            None => (act::IRQ_AFFINITY, self.change.from_text(), self.change.revert().from_text()),
        }
    }

    /// The IRQ of an act on an IRQ.
    #[must_use]
    pub fn irq(&self) -> Option<u32> {
        match self.change {
            Change::SetIrqAffinity { irq, .. } | Change::SetIrqThreadPriority { irq, .. } => Some(irq),
            _ => None,
        }
    }
}

/// An act on an IRQ's affinity: the CPUs it has (`from`, as the caller read them) and the ones asked for.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct IrqRequest {
    /// The person's login, as the daemon read it from the kernel's uid.
    pub login: String,
    /// The call.
    pub call_id: String,
    /// The IRQ.
    pub irq: u32,
    /// The live value; the act writes only while it is still this.
    pub from: CpuSet,
    /// The value asked for.
    pub to: CpuSet,
}

/// The engine: the lock, the record, and where it reads and whom it asks.
pub struct Engine<A> {
    accounts: A,
    /// Only `user_group` and `admin_group` of the daemon's configuration.
    config: Config,
    root: Root,
    usher_config: PathBuf,
    record: Mutex<HashMap<u32, VecDeque<Act>>>,
    /// Told when a caller finds the lock held, before it waits for it.
    #[cfg(test)]
    contended: Option<Box<dyn Fn() + Send + Sync>>,
}

/// How a request ended, before it is put into a reply and a line.
enum End {
    Done { reply: Reply, effective: String },
    Refused(Refusal),
    Failed { cause: String, effective: Option<String>, alarm: Option<&'static str> },
}

/// Under whose rows an act is made: the person's (they must be in `user_group`), or an administrator's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Authority {
    Person,
    Admin,
}

/// What a journal line says of a request, whichever its subject.
struct Entry {
    call_id: String,
    login: String,
    /// The members after `uid`: the thread's, or the IRQ's.
    subject: String,
    knob: &'static str,
    from: String,
    to: String,
}

impl Entry {
    fn of(request: &Request) -> Self {
        let (knob, from, to) = knob_text(&request.knob);
        Self {
            call_id: request.call_id.clone(),
            login: request.login.clone(),
            subject: format!(
                "tgid={} tid={} start_time={} comm={}",
                request.tgid,
                request.tid,
                request.start_time,
                field(&request.comm)
            ),
            knob,
            from,
            to,
        }
    }

    fn of_irq(request: &IrqRequest) -> Self {
        Self {
            call_id: request.call_id.clone(),
            login: request.login.clone(),
            subject: format!("irq={}", request.irq),
            knob: act::IRQ_AFFINITY,
            from: request.from.to_string(),
            to: request.to.to_string(),
        }
    }
}

impl<A: Accounts> Engine<A> {
    /// An engine entitling the members of `config`'s `user_group` and treating root and the members of its
    /// `admin_group` as administrators, asking `accounts`, reading every file under `root`, and p-usher's
    /// configuration at `usher_config` (on a host: [`usher::CONFIG_PATH`]).
    pub fn new(config: &Config, accounts: A, root: Root, usher_config: impl Into<PathBuf>) -> Self {
        Self {
            accounts,
            config: Config {
                user_group: config.user_group.clone(),
                admin_group: config.admin_group.clone(),
                ..Config::default()
            },
            root,
            usher_config: usher_config.into(),
            record: Mutex::default(),
            #[cfg(test)]
            contended: None,
        }
    }

    /// Carries out `request` through `knobs`, writes its journal line to `log`, and answers it.
    pub fn act(&self, request: &Request, knobs: &mut dyn Knobs, log: &mut dyn FnMut(&str)) -> Reply {
        self.act_as(None, request, knobs, log)
    }

    /// [`Engine::act`] for a caller whose uid the kernel gave: the login must resolve to that uid, else the act is
    /// refused `person_uid_shared`.
    pub fn act_as(
        &self,
        uid: Option<u32>,
        request: &Request,
        knobs: &mut dyn Knobs,
        log: &mut dyn FnMut(&str),
    ) -> Reply {
        self.act_inner(uid, request, None, Authority::Person, knobs, log)
    }

    /// [`Engine::act_as`] as an administrator: any thread, a kernel thread included, bound by no limit of the
    /// target and not by `user_group`. A caller who is neither root nor in `admin_group` is refused `not_admin`
    /// before the target is read.
    pub fn act_admin(&self, uid: u32, request: &Request, knobs: &mut dyn Knobs, log: &mut dyn FnMut(&str)) -> Reply {
        self.act_inner(Some(uid), request, None, Authority::Admin, knobs, log)
    }

    /// An administrator's act on an IRQ's affinity. A caller who is no administrator is refused `not_admin` before
    /// the IRQ is read.
    pub fn irq_act(&self, uid: u32, request: &IrqRequest, knobs: &mut dyn Knobs, log: &mut dyn FnMut(&str)) -> Reply {
        self.irq_inner(uid, request, None, knobs, log)
    }

    /// Whether the account with `uid` is an administrator: root, or a member of `admin_group`.
    ///
    /// # Errors
    /// `person_unknown`, `person_uid_shared`, or `account_database_unavailable`.
    pub fn is_admin(&self, uid: u32) -> Result<bool, Refusal> {
        let login = self.login_of(uid)?;
        match person::resolve_admin(&login, &self.config, &self.accounts) {
            Ok(_) => Ok(true),
            Err(Refusal::NotAdmin) => Ok(false),
            Err(r) => Err(r),
        }
    }

    /// Whether the account with `uid` may have its own units managed: a member of `user_group`, or an administrator
    /// (who is not bound by it). The same lookups as an act on a thread, made now.
    ///
    /// # Errors
    /// `person_unknown`, `person_uid_shared`, `person_not_entitled`, or `account_database_unavailable`.
    pub fn may_manage_units(&self, uid: u32) -> Result<Person, Refusal> {
        let login = self.login_of(uid)?;
        match self.person(&login, Some(uid), Authority::Person) {
            Ok(person) => Ok(person),
            Err((_, Refusal::PersonNotEntitled)) => self
                .person(&login, Some(uid), Authority::Admin)
                .map_err(|(_, r)| if r == Refusal::NotAdmin { Refusal::PersonNotEntitled } else { r }),
            Err((_, r)) => Err(r),
        }
    }

    /// The uid of the person `login` names, for an act through the service: an account that resolves to one uid, in
    /// `user_group`. An administrator is no more than that here: the service has no administrator's act.
    ///
    /// # Errors
    /// `person_unknown`, `person_uid_shared`, `person_not_entitled`, or `account_database_unavailable`.
    pub fn person_uid(&self, login: &str) -> Result<u32, Refusal> {
        self.person(login, None, Authority::Person).map(|p| p.uid).map_err(|(_, r)| r)
    }

    /// The call of the last act in `uid`'s record: what `undo` without an id reverts.
    #[must_use]
    pub fn last_call_of(&self, uid: u32) -> Option<String> {
        self.locked().get(&uid).and_then(|acts| acts.back()).map(|a| a.call_id.clone())
    }

    /// Reverts the act of `uid` whose call is `id` (or is the only one that starts with it): the value the act wrote
    /// is put back to the one it replaced, checked by the same rules as any change (an administrator's act by the
    /// administrator's), so it is refused where they would refuse the old value. The reverted act leaves the record.
    /// A call that is not in `uid`'s record, in any way, is refused `not_own_change`; an act with a later change of
    /// the same knob on the same subject is refused `not_latest_change`.
    pub fn revert(&self, uid: u32, id: &str, knobs: &mut dyn Knobs, log: &mut dyn FnMut(&str)) -> Reply {
        self.revert_with(uid, id, None, false, knobs, log)
    }

    /// [`Engine::revert`] under a call's identifier (`call`; a new one where it is `None`), and, with `person_only`, for
    /// an approved call through the service: an act made as an administrator is refused `not_admin`, for the service has
    /// no administrator's act (the delegation does not name the admin group), so its undo is none either.
    pub fn revert_with(
        &self,
        uid: u32,
        id: &str,
        call: Option<&str>,
        person_only: bool,
        knobs: &mut dyn Knobs,
        log: &mut dyn FnMut(&str),
    ) -> Reply {
        let unavailable = |r: Refusal| act::refused(r, REFUSED);
        let login = match self.login_of(uid) {
            Ok(login) => login,
            Err(r) => return unavailable(r),
        };
        let original = {
            let record = self.locked();
            let mine = record.get(&uid).map(|acts| acts.iter().collect::<Vec<_>>()).unwrap_or_default();
            let matching: Vec<usize> =
                (0..mine.len()).filter(|&i| !id.is_empty() && mine[i].call_id.starts_with(id)).collect();
            let [at] = matching.as_slice() else { return unavailable(Refusal::NotOwnChange) };
            let found = mine[*at];
            if mine[at + 1..].iter().any(|a| found.change.then(&a.change).is_some()) {
                return unavailable(Refusal::NotLatestChange);
            }
            found.clone()
        };
        if person_only && original.admin {
            return unavailable(Refusal::NotAdmin);
        }
        let authority = if original.admin { Authority::Admin } else { Authority::Person };
        let call_id = call.map_or_else(new_call_id, str::to_owned);
        if let Change::SetIrqAffinity { irq, from, to } = &original.change {
            let request = IrqRequest { login, call_id, irq: *irq, from: to.clone(), to: from.clone() };
            return self.irq_inner(uid, &request, Some(&original.call_id), knobs, log);
        }
        let Some(knob) = knob_of(&original.change.revert()) else { return unavailable(Refusal::AdminOnly) };
        let request = Request {
            login,
            call_id,
            tgid: original.tgid,
            tid: original.tid,
            start_time: original.start_time,
            comm: original.comm.clone(),
            knob,
        };
        self.act_inner(Some(uid), &request, Some(&original.call_id), authority, knobs, log)
    }

    fn act_inner(
        &self,
        expected: Option<u32>,
        request: &Request,
        revert_of: Option<&str>,
        authority: Authority,
        knobs: &mut dyn Knobs,
        log: &mut dyn FnMut(&str),
    ) -> Reply {
        let (uid, end) = self.run(request, expected, revert_of, authority, knobs);
        finish(&Entry::of(request), uid, end, revert_of, authority, log)
    }

    fn irq_inner(
        &self,
        expected: u32,
        request: &IrqRequest,
        revert_of: Option<&str>,
        knobs: &mut dyn Knobs,
        log: &mut dyn FnMut(&str),
    ) -> Reply {
        let (uid, end) = self.run_irq(request, expected, revert_of, knobs);
        finish(&Entry::of_irq(request), uid, end, revert_of, Authority::Admin, log)
    }

    /// The login of the account with `uid`, for a change on that person's behalf.
    ///
    /// # Errors
    /// `person_unknown`, or `account_database_unavailable` when the database did not answer.
    pub fn login_of(&self, uid: u32) -> Result<String, Refusal> {
        match self.accounts.login_of(uid) {
            Ok(Some(login)) => Ok(login),
            Ok(None) => Err(Refusal::PersonUnknown),
            Err(_) => Err(Refusal::AccountDatabaseUnavailable),
        }
    }

    /// Where the engine reads: the real knobs of an act belong under the same root.
    #[must_use]
    pub fn root(&self) -> &Root {
        &self.root
    }

    /// The acts of `uid` in the record, oldest first.
    #[must_use]
    pub fn acts_of(&self, uid: u32) -> Vec<Act> {
        self.locked().get(&uid).map(|acts| acts.iter().cloned().collect()).unwrap_or_default()
    }

    // A panic under the lock cannot leave the record half-written: a push is the only write.
    fn locked(&self) -> std::sync::MutexGuard<'_, HashMap<u32, VecDeque<Act>>> {
        #[cfg(test)]
        if let (Err(std::sync::TryLockError::WouldBlock), Some(tell)) = (self.record.try_lock(), &self.contended) {
            tell();
        }
        self.record.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The person `login` names, entitled or an administrator as `authority` says, and, where the caller's uid is
    /// known, the same uid. A refusal comes with the uid it is logged under: the login's, once it resolved.
    fn person(
        &self,
        login: &str,
        expected: Option<u32>,
        authority: Authority,
    ) -> Result<Person, (Option<u32>, Refusal)> {
        let person = match authority {
            Authority::Person => person::resolve(login, &self.config, &self.accounts),
            Authority::Admin => person::resolve_admin(login, &self.config, &self.accounts),
        }
        .map_err(|r| (None, r))?;
        if expected.is_some_and(|uid| uid != person.uid) {
            return Err((Some(person.uid), Refusal::PersonUidShared));
        }
        Ok(person)
    }

    fn run(
        &self,
        request: &Request,
        expected: Option<u32>,
        revert_of: Option<&str>,
        authority: Authority,
        knobs: &mut dyn Knobs,
    ) -> (Option<u32>, End) {
        let person = match self.person(&request.login, expected, authority) {
            Ok(p) => p,
            Err((uid, r)) => return (uid, End::Refused(r)),
        };
        let mut record = self.locked();
        let role = match authority {
            Authority::Person => Role::Person(person.uid),
            Authority::Admin => Role::Admin,
        };
        let change = match self.check(request, role) {
            Ok(change) => change,
            Err(r) => return (Some(person.uid), End::Refused(r)),
        };
        let end = apply(request, &change, knobs);
        if let End::Done { effective, .. } = &end {
            remember(
                &mut record,
                revert_of,
                Act {
                    call_id: request.call_id.clone(),
                    login: person.login,
                    uid: person.uid,
                    tgid: request.tgid,
                    tid: request.tid,
                    start_time: request.start_time,
                    comm: request.comm.clone(),
                    change,
                    effective: effective.clone(),
                    admin: authority == Authority::Admin,
                    time: SystemTime::now(),
                },
            );
        }
        (Some(person.uid), end)
    }

    fn run_irq(
        &self,
        request: &IrqRequest,
        expected: u32,
        revert_of: Option<&str>,
        knobs: &mut dyn Knobs,
    ) -> (Option<u32>, End) {
        let person = match self.person(&request.login, Some(expected), Authority::Admin) {
            Ok(p) => p,
            Err((uid, r)) => return (uid, End::Refused(r)),
        };
        let mut record = self.locked();
        let online = match cpus::online(&self.root) {
            Ok(online) => online,
            Err(_) => return (Some(person.uid), End::Refused(Refusal::FactsUnreadable)),
        };
        if request.to.is_empty() || !request.to.difference(&online).is_empty() {
            return (Some(person.uid), End::Refused(Refusal::CpusNotOnline));
        }
        let change = Change::SetIrqAffinity { irq: request.irq, from: request.from.clone(), to: request.to.clone() };
        let end = match change.apply(knobs) {
            Applied::Skipped { .. } => End::Refused(Refusal::ValueMoved),
            Applied::Gone => End::Refused(Refusal::IrqGone),
            Applied::Refused { .. } => End::Refused(Refusal::KernelRefused),
            Applied::Failed { errno } => {
                End::Failed { cause: format!("read_errno_{errno}"), effective: None, alarm: None }
            }
            Applied::Done { read_back } => {
                let kernel = irq_effective(&self.root, request.irq);
                let reply = act::irq_done(
                    &request.call_id,
                    request.irq,
                    &request.from,
                    &request.to,
                    &read_back,
                    kernel.as_ref(),
                    change.side_effect(),
                );
                match reply {
                    Ok(reply) => End::Done { reply, effective: read_back },
                    Err(_) => End::Failed { cause: "reply_unbuilt".into(), effective: Some(read_back), alarm: None },
                }
            }
        };
        if let End::Done { effective, .. } = &end {
            remember(
                &mut record,
                revert_of,
                Act {
                    call_id: request.call_id.clone(),
                    login: person.login,
                    uid: person.uid,
                    tgid: 0,
                    tid: 0,
                    start_time: 0,
                    comm: format!("irq {}", request.irq),
                    change,
                    effective: effective.clone(),
                    admin: true,
                    time: SystemTime::now(),
                },
            );
        }
        (Some(person.uid), end)
    }

    /// The facts read afresh, compared with the call, and the table's answer.
    fn check(&self, request: &Request, role: Role) -> Result<Change, Refusal> {
        let target = task::read_thread_facts(&self.root, request.tgid, request.tid)
            .map_err(|e| if e.is_gone() { Refusal::ThreadGone } else { Refusal::FactsUnreadable })?;
        if target.start_time != request.start_time || !request.names_comm(&target.stat_comm) {
            return Err(Refusal::TargetChanged);
        }
        let limits = match limits::read_limits(&self.root, request.tgid) {
            Ok(l) => TargetLimits::of(&l),
            Err(e) if e.is_gone() => return Err(Refusal::ThreadGone),
            Err(_) => TargetLimits::Unreadable,
        };
        let keys = || p_ermit::settings::read_toml_optional::<usher::Keys>(&self.usher_config).map_err(drop);
        let allowed =
            usher::allowed_set(&self.root, keys, drop).map_or(AllowedCpus::Unreadable, |a| AllowedCpus::Cpus(a.cpus));
        let online = cpus::online(&self.root).map_err(|_| Refusal::FactsUnreadable)?;
        request.authorize_as(role, &target, &Facts { allowed, online, limits })
    }
}

/// Puts a done act into the record, or, for a revert, takes the act it undoes out.
fn remember(record: &mut HashMap<u32, VecDeque<Act>>, revert_of: Option<&str>, act: Act) {
    let acts = record.entry(act.uid).or_default();
    if let Some(of) = revert_of {
        acts.retain(|a| a.call_id != of);
        return;
    }
    if acts.len() >= RECORD_PER_UID {
        acts.pop_front();
    }
    acts.push_back(act);
}

/// The CPUs the kernel runs `irq` on, where it tells.
fn irq_effective(root: &Root, irq: u32) -> Option<CpuSet> {
    let path = root.proc.join("irq").join(irq.to_string()).join("effective_affinity_list");
    CpuSet::parse_list(&p_roc::text::read_to_string(path).ok()?).ok()
}

/// The reply and the journal line of an end.
fn finish(
    entry: &Entry,
    uid: Option<u32>,
    end: End,
    revert_of: Option<&str>,
    authority: Authority,
    log: &mut dyn FnMut(&str),
) -> Reply {
    let admin = authority == Authority::Admin;
    let line = |result: &str, effective: Option<&str>| fields(entry, uid, admin, result, effective, revert_of);
    match end {
        End::Done { reply, effective } => {
            log(&format!("player: act {}", line("done", Some(&effective))));
            reply
        }
        End::Refused(r) => {
            log(&format!("player: act {}", line(&format!("refused:{r}"), None)));
            act::refused(r, REFUSED)
        }
        End::Failed { cause, effective, alarm } => {
            if let Some(why) = alarm {
                let fields = line(&format!("failed:{why}"), effective.as_deref());
                log(&format!("player: alarm: acted on a replaced or vanished thread: {fields}"));
            }
            log(&format!("player: act {}", line(&format!("failed:{cause}"), effective.as_deref())));
            act::failed()
        }
    }
}

/// The write and what followed it. `Applied::Failed` is a failed read before the write or after it, which p-roc does
/// not tell apart: both are `failed`.
fn apply(request: &Request, change: &Change, knobs: &mut dyn Knobs) -> End {
    match change.apply(knobs) {
        Applied::Skipped { .. } => End::Refused(Refusal::ValueMoved),
        Applied::Gone => End::Refused(Refusal::ThreadGone),
        Applied::Refused { .. } => End::Refused(Refusal::KernelRefused),
        Applied::Failed { errno } => {
            End::Failed { cause: format!("read_errno_{errno}"), effective: None, alarm: replaced(request, knobs) }
        }
        Applied::Done { read_back } => {
            if let Some(why) = replaced(request, knobs) {
                return End::Failed { cause: why.to_owned(), effective: Some(read_back), alarm: Some(why) };
            }
            match act::done(request, &read_back) {
                Ok(reply) => End::Done { reply, effective: read_back },
                Err(_) => End::Failed { cause: "read_back_unparsed".into(), effective: Some(read_back), alarm: None },
            }
        }
    }
}

/// Why the thread is no longer the call's after the write, if it is not.
fn replaced(request: &Request, knobs: &mut dyn Knobs) -> Option<&'static str> {
    match knobs.start_time(request.tid) {
        Ok(t) if t == request.start_time => None,
        Ok(_) => Some("thread_replaced"),
        Err(e) if sys::is_gone(&e) => Some("thread_vanished"),
        Err(_) => Some("start_time_unreadable"),
    }
}

/// The knob of a thread change; `None` for an IRQ's or an interface's.
fn knob_of(change: &Change) -> Option<Knob> {
    use crate::authz::NewPolicy;
    Some(match change {
        Change::SetAffinity { from, to, .. } => Knob::Affinity(act::Values { from: from.clone(), to: to.clone() }),
        Change::SetNice { from, to, .. } => Knob::Nice(act::Values { from: i32::from(*from), to: i32::from(*to) }),
        Change::SetPolicy { from, to, .. } => Knob::Policy(act::Values {
            from: NewPolicy::from_parts(from.0, from.1)?,
            to: NewPolicy::from_parts(to.0, to.1)?,
        }),
        Change::SetIrqAffinity { .. }
        | Change::SetIrqThreadPriority { .. }
        | Change::SetRing { .. }
        | Change::SetCoalesce { .. }
        | Change::SetLinkUp { .. } => return None,
    })
}

/// A new call identifier: a version 4 UUID in lower case, from the kernel's random source.
#[must_use]
pub fn new_call_id() -> String {
    let mut bytes = [0u8; 16];
    if std::fs::File::open("/dev/urandom").and_then(|mut f| std::io::Read::read_exact(&mut f, &mut bytes)).is_err() {
        // Not a secret, only a name for a journal line: the clock and a counter will do where the source is closed.
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let t = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        bytes[..8].copy_from_slice(&(t as u64).to_le_bytes());
        bytes[8..].copy_from_slice(&n.to_le_bytes());
    }
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

/// The knob's name and its `from` and `to` in the text form of p-roc's `Change::live`.
fn knob_text(knob: &Knob) -> (&'static str, String, String) {
    let policy = |p: crate::authz::NewPolicy| {
        let (policy, priority) = p.parts();
        format!("{} {priority}", policy.short())
    };
    match knob {
        Knob::Affinity(v) => ("affinity", v.from.to_string(), v.to.to_string()),
        Knob::Nice(v) => ("nice", v.from.to_string(), v.to.to_string()),
        Knob::Policy(v) => ("policy", policy(v.from), policy(v.to)),
    }
}

/// A value fit for a journal line: escaped, clipped, and without a space, so the line splits at its spaces.
pub(crate) fn field(value: &str) -> String {
    p_ermit::text::escape_clipped(value, LOG_CHARS).text.replace(' ', "\\u{20}")
}

fn fields(
    entry: &Entry,
    uid: Option<u32>,
    admin: bool,
    result: &str,
    effective: Option<&str>,
    revert_of: Option<&str>,
) -> String {
    let uid = uid.map_or_else(|| "-".to_owned(), |u| u.to_string());
    let admin = if admin { " admin=1" } else { "" };
    let mut line = format!(
        "call={} login={} uid={uid}{admin} {} knob={} from={} to={} result={}",
        field(&entry.call_id),
        field(&entry.login),
        entry.subject,
        entry.knob,
        field(&entry.from),
        field(&entry.to),
        field(result),
    );
    if let Some(e) = effective {
        let _ = write!(line, " effective={}", field(e));
    }
    if let Some(of) = revert_of {
        let _ = write!(line, " revert_of={}", field(of));
    }
    line
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::io;
    use std::sync::{Arc, mpsc};

    use axum::http::StatusCode;
    use p_ermit::peer::Account;
    use p_roc::sys::{FakeKnobs, FakeTask};
    use p_roc::{CpuSet, Policy};
    use serde_json::{Value as Json, json};

    use super::*;
    use crate::guard::HANG_GUARD;
    use crate::person::Unanswered;

    const ME: u32 = 1000;
    const CALL: &str = "3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f";
    const TGID: i32 = 4242;
    const TID: i32 = 4243;
    const START: u64 = 987_654;

    const ANN: u32 = 1002;

    /// `jan` (1000) is in `rt`; `bob` (1001) is not; `ann` (1002) is in `wheel`, the administrators' group, and not
    /// in `rt`; `root` is root.
    struct Db;

    impl Accounts for Db {
        fn account(&self, login: &str) -> Result<Option<Account>, Unanswered> {
            Ok(match login {
                "jan" => Some(Account { uid: ME, gid: ME }),
                "bob" => Some(Account { uid: 1001, gid: 1001 }),
                "ann" => Some(Account { uid: ANN, gid: ANN }),
                "root" => Some(Account { uid: 0, gid: 0 }),
                _ => None,
            })
        }

        fn login_of(&self, uid: u32) -> Result<Option<String>, Unanswered> {
            Ok(match uid {
                ME => Some("jan".into()),
                1001 => Some("bob".into()),
                ANN => Some("ann".into()),
                0 => Some("root".into()),
                _ => None,
            })
        }

        fn groups(&self, login: &str, _gid: u32) -> Result<Vec<String>, Unanswered> {
            Ok(match login {
                "jan" => vec!["jan".into(), "rt".into()],
                "ann" => vec!["ann".into(), "wheel".into()],
                _ => vec![login.into()],
            })
        }
    }

    /// A fake host: `/proc`, the CPU files and `/run` in a temporary directory; no p-usher configuration.
    struct Host {
        dir: tempfile::TempDir,
        root: Root,
    }

    /// The thread `TGID`/`TID` of the fake host.
    struct Thread {
        uid: u32,
        kthread: bool,
        comm: &'static str,
        policy: (Policy, u8),
        nice: i8,
        rtprio_limit: u32,
    }

    fn mine() -> Thread {
        Thread { uid: ME, kthread: false, comm: "worker", policy: (Policy::Other, 0), nice: 0, rtprio_limit: 0 }
    }

    fn host() -> Host {
        let dir = tempfile::tempdir().unwrap();
        let cpu = dir.path().join("sys/devices/system/cpu");
        fs::create_dir_all(&cpu).unwrap();
        fs::create_dir_all(dir.path().join("run")).unwrap();
        fs::write(cpu.join("online"), "0-3\n").unwrap();
        fs::write(cpu.join("isolated"), "\n").unwrap();
        let p = dir.path();
        let root = Root::new(p.join("proc"), p.join("sys"), p.join("dev")).with_run(p.join("run"));
        Host { dir, root }
    }

    impl Host {
        fn with(t: &Thread) -> Self {
            let h = host();
            h.thread(t);
            h
        }

        fn thread(&self, t: &Thread) {
            let (policy, rt) = t.policy;
            let raw = match policy {
                Policy::Fifo => 1,
                Policy::Rr => 2,
                _ => 0,
            };
            let (comm, nice, uid) = (t.comm, t.nice, t.uid);
            let flags = if t.kthread { 0x0020_0000 } else { 0 };
            let prio = if rt > 0 { -1 - i32::from(rt) } else { 20 + i32::from(nice) };
            let stat = format!(
                "{TID} ({comm}) S 1 {TGID} {TGID} 0 -1 {flags} 101 0 0 0 7 3 0 0 {prio} {nice} 1 0 {START} 8388608 200 \
                 18446744073709551615 1 1 0 0 0 0 0 0 0 0 0 0 17 3 {rt} {raw} 0 0 0 0 0 0 0 0 0 0 0\n"
            );
            let status = format!(
                "Name:\t{comm}\nTgid:\t{TGID}\nPid:\t{TID}\nUid:\t{uid}\t{uid}\t{uid}\t{uid}\n\
                 Gid:\t{uid}\t{uid}\t{uid}\t{uid}\nCpus_allowed_list:\t0-3\n"
            );
            let limits = format!(
                "Limit                     Soft Limit           Hard Limit           Units\n\
                 Max nice priority         0                    0\n\
                 Max realtime priority     {0}                    {0}\n",
                t.rtprio_limit
            );
            let process = self.root.proc.join(TGID.to_string());
            let dir = process.join("task").join(TID.to_string());
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("stat"), stat).unwrap();
            fs::write(dir.join("status"), status).unwrap();
            fs::write(process.join("limits"), limits).unwrap();
        }

        fn engine(&self) -> Engine<Db> {
            let config = Config { user_group: Some("rt".into()), ..Config::default() };
            Engine::new(&config, Db, self.root.clone(), self.dir.path().join("p-usher.toml"))
        }
    }

    fn knobs_of(t: &Thread) -> FakeKnobs {
        let mut k = FakeKnobs::default();
        let all = CpuSet::parse_list("0-3").unwrap();
        k.tasks.insert(TID, FakeTask { policy: t.policy, nice: t.nice, ..FakeTask::new(START, all) });
        k
    }

    fn request(knob: &str, from: &Json, to: &Json) -> Request {
        let body = json!({
            "schema_version": 1, "login": "jan", "call_id": CALL, "tgid": TGID, "tid": TID,
            "start_time": START, "comm": "worker", "knob": knob, "from": from, "to": to,
        });
        act::parse(body.to_string().as_bytes()).unwrap()
    }

    fn nice(from: i32, to: i32) -> Request {
        request("nice", &json!(from), &json!(to))
    }

    fn policy(word: &str, priority: u8) -> Json {
        json!({ "policy": word, "priority": priority })
    }

    fn run(engine: &Engine<Db>, request: &Request, knobs: &mut dyn Knobs) -> (Reply, Vec<String>) {
        let mut lines = Vec::new();
        let reply = engine.act(request, knobs, &mut |l: &str| lines.push(l.to_owned()));
        (reply, lines)
    }

    fn check_of(reply: &Reply) -> String {
        let body: Json = serde_json::from_str(&reply.body).unwrap();
        body["error"]["check"].as_str().unwrap_or_default().to_owned()
    }

    #[test]
    fn a_nice_raise_of_the_persons_own_thread_is_done_logged_and_recorded() {
        let t = mine();
        let h = Host::with(&t);
        let engine = h.engine();
        let mut k = knobs_of(&t);
        let (reply, lines) = run(&engine, &nice(0, 5), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(serde_json::from_str::<Json>(&reply.body).unwrap()["effective"], json!(5));
        assert_eq!(
            lines,
            [format!(
                "player: act call={CALL} login=jan uid=1000 tgid={TGID} tid={TID} start_time={START} comm=worker \
                 knob=nice from=0 to=5 result=done effective=5"
            )]
        );
        assert_eq!(k.log, ["set_nice 4243 5"]);
        let acts = engine.acts_of(ME);
        assert_eq!(acts.len(), 1);
        let a = &acts[0];
        assert_eq!(
            (a.call_id.as_str(), a.login.as_str(), a.uid, a.tgid, a.tid, a.start_time, a.effective.as_str()),
            (CALL, "jan", ME, TGID, TID, START, "5")
        );
        assert_eq!(a.change, Change::SetNice { tid: TID, from: 0, to: 5 });
    }

    #[test]
    fn a_line_splits_at_its_spaces_and_an_unresolved_person_has_no_uid() {
        let t = Thread { comm: "a b", ..mine() };
        let h = Host::with(&t);
        let engine = h.engine();
        let mut r = request("policy", &policy("other", 0), &policy("fifo", 10));
        r.comm = "a b".into();
        let (reply, lines) = run(&engine, &r, &mut knobs_of(&t));
        assert_eq!(check_of(&reply), "rt_not_permitted");
        assert!(
            lines[0].ends_with(
                "uid=1000 tgid=4242 tid=4243 start_time=987654 comm=a\\u{20}b knob=policy from=other\\u{20}0 \
                 to=fifo\\u{20}10 result=refused:rt_not_permitted"
            ),
            "{}",
            lines[0]
        );
        r.login = "nobody here".into();
        let (reply, lines) = run(&engine, &r, &mut knobs_of(&t));
        assert_eq!(check_of(&reply), "person_unknown");
        assert!(lines[0].contains(" login=nobody\\u{20}here uid=- "), "{}", lines[0]);
    }

    #[test]
    fn target_changed_comes_before_the_table() {
        let t = Thread { uid: 1001, ..mine() };
        let h = Host::with(&t);
        let engine = h.engine();
        let mut k = knobs_of(&t);
        let mut late = nice(0, 5);
        late.start_time = START + 1;
        let mut renamed = nice(0, 5);
        renamed.comm = "other".into();
        for r in [&late, &renamed] {
            let (reply, _) = run(&engine, r, &mut k);
            assert_eq!(check_of(&reply), "target_changed", "{r:?}");
        }
        let (reply, _) = run(&engine, &nice(0, 5), &mut k);
        assert_eq!(check_of(&reply), "not_own_thread");
        assert!(k.log.is_empty(), "{:?}", k.log);
    }

    #[test]
    fn a_live_value_other_than_from_is_value_moved_and_nothing_is_written() {
        let t = Thread { nice: 3, ..mine() };
        let h = Host::with(&t);
        let mut k = knobs_of(&t);
        let (reply, lines) = run(&h.engine(), &nice(0, 5), &mut k);
        assert_eq!((reply.status, check_of(&reply)), (StatusCode::UNPROCESSABLE_ENTITY, "value_moved".into()));
        assert!(lines[0].ends_with("result=refused:value_moved"), "{}", lines[0]);
        assert!(k.log.is_empty(), "{:?}", k.log);
        assert_eq!(k.tasks[&TID].nice, 3);
    }

    #[test]
    fn a_start_time_that_differs_after_the_act_is_failed_with_an_alarm() {
        let t = mine();
        let h = Host::with(&t);
        let engine = h.engine();
        let mut k = knobs_of(&t);
        k.tasks.get_mut(&TID).unwrap().start = START + 1;
        let (reply, lines) = run(&engine, &nice(0, 5), &mut k);
        assert_eq!((reply.status, check_of(&reply)), (StatusCode::INTERNAL_SERVER_ERROR, "failed".into()));
        let fields = format!(
            "call={CALL} login=jan uid=1000 tgid={TGID} tid={TID} start_time={START} comm=worker knob=nice from=0 to=5 \
             result=failed:thread_replaced effective=5"
        );
        assert_eq!(
            lines,
            [
                format!("player: alarm: acted on a replaced or vanished thread: {fields}"),
                format!("player: act {fields}")
            ]
        );
        assert!(engine.acts_of(ME).is_empty());
    }

    #[test]
    fn an_unreadable_allowed_set_refuses_only_a_realtime_result() {
        let t = Thread { rtprio_limit: 50, ..mine() };
        let h = Host::with(&t);
        let engine = h.engine();
        let isolated = h.root.sys.join("devices/system/cpu/isolated");
        fs::remove_file(&isolated).unwrap();
        let mut k = knobs_of(&t);
        let fifo = request("policy", &policy("other", 0), &policy("fifo", 10));
        let (reply, _) = run(&engine, &fifo, &mut k);
        assert_eq!(check_of(&reply), "allowed_set_unreadable");
        assert!(reply.body.contains("\"class\":\"unavailable\""), "{}", reply.body);
        let (reply, _) = run(&engine, &request("affinity", &json!("0-3"), &json!("1")), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.log, ["set_affinity 4243 1"]);
        fs::write(&isolated, "\n").unwrap();
        let (reply, _) = run(&engine, &fifo, &mut k);
        assert_eq!(reply.status, StatusCode::OK, "with the allowed set read: {}", reply.body);
    }

    #[test]
    fn a_person_not_in_user_group_is_refused_before_anything_of_the_target_is_read() {
        // No `/proc` at all: a read for the target answers `thread_gone`, as the entitled person shows.
        let h = host();
        let engine = h.engine();
        let mut k = FakeKnobs::default();
        let mut r = nice(0, 5);
        r.login = "bob".into();
        let (reply, lines) = run(&engine, &r, &mut k);
        assert_eq!(check_of(&reply), "person_not_entitled");
        assert!(lines[0].contains(" login=bob uid=- "), "{}", lines[0]);
        let (reply, _) = run(&engine, &nice(0, 5), &mut k);
        assert_eq!(check_of(&reply), "thread_gone");
        assert!(k.log.is_empty());
    }

    const CALL2: &str = "4f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f";
    const IRQ: u32 = 45;

    fn cpus(list: &str) -> CpuSet {
        CpuSet::parse_list(list).unwrap()
    }

    /// The request as `login` makes it, under its own call.
    fn by(login: &str, call: &str, mut r: Request) -> Request {
        r.login = login.into();
        r.call_id = call.into();
        r
    }

    fn knobs_with_irq(t: &Thread) -> FakeKnobs {
        let mut k = knobs_of(t);
        k.irqs.insert(IRQ, p_roc::sys::FakeIrq { affinity: cpus("0-3"), managed: false });
        k
    }

    fn irq_request(login: &str, call: &str, from: &str, to: &str) -> IrqRequest {
        IrqRequest { login: login.into(), call_id: call.into(), irq: IRQ, from: cpus(from), to: cpus(to) }
    }

    fn undone(engine: &Engine<Db>, uid: u32, id: &str, knobs: &mut dyn Knobs) -> (Reply, Vec<String>) {
        let mut lines = Vec::new();
        let reply = engine.revert(uid, &id[..8], knobs, &mut |l: &str| lines.push(l.to_owned()));
        (reply, lines)
    }

    #[test]
    fn undo_restores_the_replaced_value_under_the_same_rules() {
        // A person's own thread: an affinity change is put back, and the undone act leaves the record.
        let t = mine();
        let h = Host::with(&t);
        let engine = h.engine();
        let mut k = knobs_of(&t);
        let (reply, _) = run(&engine, &request("affinity", &json!("0-3"), &json!("1")), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let (reply, lines) = undone(&engine, ME, CALL, &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.tasks[&TID].affinity, cpus("0-3"));
        assert!(engine.acts_of(ME).is_empty());
        assert!(lines[0].contains(&format!(" revert_of={CALL}")), "{}", lines[0]);

        // The person's rules: with stock limits a nice raise is not undone, for lowering nice is above them. The
        // act stays in the record and nothing is written.
        let (reply, _) = run(&engine, &nice(0, 5), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let written = k.log.len();
        h.thread(&Thread { nice: 5, ..mine() });
        let (reply, _) = undone(&engine, ME, CALL, &mut k);
        assert_eq!(check_of(&reply), "nice_below_limit");
        assert_eq!((k.log.len(), k.tasks[&TID].nice, engine.acts_of(ME).len()), (written, 5, 1));

        // An administrator's: the same undo of another person's thread is theirs to make, and so is an IRQ's.
        let t = Thread { uid: 1001, ..mine() };
        let h = Host::with(&t);
        let engine = h.engine();
        let mut k = knobs_with_irq(&t);
        let (reply, _) = engine_admin(&engine, ANN, &by("ann", CALL, nice(0, 5)), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let mut lines = Vec::new();
        let reply = engine.irq_act(ANN, &irq_request("ann", CALL2, "0-3", "2"), &mut k, &mut |l: &str| {
            lines.push(l.to_owned());
        });
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.irqs[&IRQ].affinity, cpus("2"));
        // The later change of the same knob goes first; another IRQ or thread does not hold an undo back.
        let (reply, _) = undone(&engine, ANN, CALL2, &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.irqs[&IRQ].affinity, cpus("0-3"));
        let (reply, lines) = undone(&engine, ANN, CALL, &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.tasks[&TID].nice, 0, "{lines:?}");
        assert!(lines[0].contains(" uid=1002 admin=1 "), "{}", lines[0]);
        assert!(engine.acts_of(ANN).is_empty());
        // Nobody undoes what is another's.
        let (reply, _) = engine_admin(&engine, ANN, &by("ann", CALL, nice(0, 5)), &mut k);
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(check_of(&undone(&engine, 0, CALL, &mut k).0), "not_own_change");
    }

    fn engine_admin(engine: &Engine<Db>, uid: u32, request: &Request, knobs: &mut dyn Knobs) -> (Reply, Vec<String>) {
        let mut lines = Vec::new();
        let reply = engine.act_admin(uid, request, knobs, &mut |l: &str| lines.push(l.to_owned()));
        (reply, lines)
    }

    #[test]
    fn an_admin_act_is_refused_to_a_person_who_is_no_admin() {
        let kernel = Thread { uid: 0, kthread: true, comm: "irq/45-lan0", policy: (Policy::Fifo, 50), ..mine() };
        let h = Host::with(&kernel);
        let engine = h.engine();
        let mut k = knobs_with_irq(&kernel);
        let mut kernel_nice = by("ann", CALL, nice(0, 5));
        kernel_nice.comm = "irq/45-lan0".into();
        // jan is entitled to tune her own threads and bob is nobody; neither is root or in `wheel`.
        for (uid, login) in [(ME, "jan"), (1001, "bob")] {
            assert_eq!(engine.is_admin(uid), Ok(false), "{login}");
            let (reply, lines) = engine_admin(&engine, uid, &by(login, CALL, kernel_nice.clone()), &mut k);
            assert_eq!(check_of(&reply), "not_admin", "{login}: a kernel thread");
            assert!(lines[0].contains(" admin=1 ") && lines[0].ends_with("result=refused:not_admin"), "{}", lines[0]);
            let mut lines = Vec::new();
            let reply = engine.irq_act(uid, &irq_request(login, CALL, "0-3", "1"), &mut k, &mut |l: &str| {
                lines.push(l.to_owned());
            });
            assert_eq!(check_of(&reply), "not_admin", "{login}: an IRQ");
            assert!(lines[0].contains(" irq=45 "), "{}", lines[0]);
        }
        // Asked as an ordinary act, the thread is still not hers.
        let (reply, _) = run(&engine, &by("jan", CALL, kernel_nice.clone()), &mut k);
        assert_eq!(check_of(&reply), "kernel_thread");
        // A login that is not the caller's is no way to be an administrator.
        let (reply, lines) = engine_admin(&engine, ME, &by("ann", CALL, kernel_nice.clone()), &mut k);
        assert_eq!(check_of(&reply), "person_uid_shared");
        assert!(lines[0].contains(" uid=1002 "), "{}", lines[0]);
        assert!(k.log.is_empty(), "{:?}", k.log);
        assert_eq!(k.irqs[&IRQ].affinity, cpus("0-3"));

        // Root and a member of `wheel` are administrators, without `user_group`, and bound by no limit of the thread.
        assert_eq!((engine.is_admin(0), engine.is_admin(ANN)), (Ok(true), Ok(true)));
        let (reply, _) = engine_admin(&engine, ANN, &by("ann", CALL, kernel_nice), &mut k);
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        let reply = engine.irq_act(0, &irq_request("root", CALL2, "0-3", "1"), &mut k, &mut |_: &str| {});
        assert_eq!(reply.status, StatusCode::OK, "{}", reply.body);
        assert_eq!(k.log, ["set_nice 4243 5", "set_irq_affinity 45 1"]);
    }

    /// [`FakeKnobs`] shared between threads, with a step of the test's own after each read of a value: the window
    /// between an act's check of the live value and its write.
    struct Held<F>(Arc<Mutex<FakeKnobs>>, F);

    impl<F: FnMut()> Held<F> {
        fn read<T>(&mut self, f: impl FnOnce(&mut FakeKnobs) -> io::Result<T>) -> io::Result<T> {
            let v = f(&mut self.0.lock().unwrap());
            (self.1)();
            v
        }

        fn write<T>(&self, f: impl FnOnce(&mut FakeKnobs) -> T) -> T {
            f(&mut self.0.lock().unwrap())
        }
    }

    impl<F: FnMut()> Knobs for Held<F> {
        fn affinity(&mut self, tid: i32) -> io::Result<CpuSet> {
            self.read(|k| k.affinity(tid))
        }
        fn set_affinity(&mut self, tid: i32, cpus: &CpuSet) -> io::Result<()> {
            self.write(|k| k.set_affinity(tid, cpus))
        }
        fn policy(&mut self, tid: i32) -> io::Result<(Policy, u8)> {
            self.read(|k| k.policy(tid))
        }
        fn set_policy(&mut self, tid: i32, policy: Policy, priority: u8) -> io::Result<()> {
            self.write(|k| k.set_policy(tid, policy, priority))
        }
        fn nice(&mut self, tid: i32) -> io::Result<i8> {
            self.read(|k| k.nice(tid))
        }
        fn set_nice(&mut self, tid: i32, nice: i8) -> io::Result<()> {
            self.write(|k| k.set_nice(tid, nice))
        }
        fn irq_affinity(&mut self, irq: u32) -> io::Result<CpuSet> {
            self.read(|k| k.irq_affinity(irq))
        }
        fn set_irq_affinity(&mut self, irq: u32, cpus: &CpuSet) -> io::Result<()> {
            self.write(|k| k.set_irq_affinity(irq, cpus))
        }
        fn start_time(&mut self, pid: i32) -> io::Result<u64> {
            self.write(|k| k.start_time(pid))
        }
        fn signal(&mut self, pid: i32, signal: i32) -> io::Result<()> {
            self.write(|k| k.signal(pid, signal))
        }
    }

    #[test]
    fn two_acts_on_the_same_thread_do_not_interleave() {
        let t = mine();
        let h = Host::with(&t);
        let mut engine = h.engine();
        let shared = Arc::new(Mutex::new(knobs_of(&t)));
        // What the second act does while the first stands between its read and its write: it either waits for the
        // lock or reads the value itself.
        let (tell, heard) = mpsc::channel();
        let blocked = tell.clone();
        engine.contended = Some(Box::new(move || {
            let _ = blocked.send("waits for the lock");
        }));
        let (go, went) = mpsc::channel();
        let mut statuses: Vec<StatusCode> = std::thread::scope(|s| {
            let engine = &engine;
            let first = {
                let shared = Arc::clone(&shared);
                let mut held = false;
                let step = move || {
                    if !std::mem::replace(&mut held, true) {
                        go.send(()).unwrap();
                        let second = heard.recv_timeout(HANG_GUARD).expect("the second act neither waits nor reads");
                        assert_eq!(second, "waits for the lock");
                    }
                };
                s.spawn(move || engine.act(&nice(0, 5), &mut Held(shared, step), &mut |_: &str| {}).status)
            };
            let shared = Arc::clone(&shared);
            let second = s.spawn(move || {
                went.recv().unwrap();
                let read = move || {
                    let _ = tell.send("reads");
                };
                engine.act(&nice(0, 5), &mut Held(shared, read), &mut |_: &str| {}).status
            });
            [first, second].into_iter().map(|a| a.join().unwrap()).collect()
        });
        statuses.sort();
        // Interleaved, both would read 0 before either wrote, and both would be done.
        assert_eq!(statuses, [StatusCode::OK, StatusCode::UNPROCESSABLE_ENTITY]);
        assert_eq!(shared.lock().unwrap().log, ["set_nice 4243 5"]);
    }
}
