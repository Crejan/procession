//! The authorization table for a person tuning a thread: [`decide`], a pure function of what was already read.
//! The person is a resolved uid; the target is p-roc's [`ThreadFacts`]. Rows are tried in order, the first refusal
//! wins. A target other than a thread cannot be expressed here, so the row for it (`admin_only`) has no code.
//! The bounds are the target process's own soft `RLIMIT_NICE` and `RLIMIT_RTPRIO`, as the kernel checks them for
//! an unprivileged caller. No revert action.
//!
//! An administrator ([`Role::Admin`], decided by `person::resolve_admin`) is bound by none of the rows that bound a
//! person: not the thread's owner, not a kernel thread, not the allowed set and not the limits. What stays is what
//! makes a value one the kernel can take: a policy offered, CPUs that are online, a value in its range.

use p_roc::limits::{Limits, Value};
use p_roc::task::ThreadFacts;
use p_roc::{CpuSet, Policy};

/// Whose rows decide an act.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Role {
    /// A person with this uid, on a thread of their own, within the target's limits.
    Person(u32),
    /// An administrator: any thread, no limit of the target.
    Admin,
}

/// What a person asks to do to a thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// `sched_setaffinity` to this set.
    SetAffinity(CpuSet),
    /// The nice value.
    SetNice(i32),
    /// The policy, with its priority for a realtime one.
    SetPolicy(NewPolicy),
}

/// A policy a person may ask for.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NewPolicy {
    /// `SCHED_OTHER`.
    Other,
    /// `SCHED_FIFO` at this priority.
    Fifo(u8),
    /// `SCHED_RR` at this priority.
    Rr(u8),
}

impl NewPolicy {
    /// `policy` at `priority`, if a person may ask for it: other, fifo or rr, and other only at 0. A realtime
    /// priority out of range is kept for [`decide`] to refuse.
    #[must_use]
    pub fn from_parts(policy: Policy, priority: u8) -> Option<Self> {
        match (policy, priority) {
            (Policy::Other, 0) => Some(Self::Other),
            (Policy::Fifo, p) => Some(Self::Fifo(p)),
            (Policy::Rr, p) => Some(Self::Rr(p)),
            _ => None,
        }
    }

    /// The policy and its priority, other at 0.
    #[must_use]
    pub fn parts(self) -> (Policy, u8) {
        match self {
            Self::Other => (Policy::Other, 0),
            Self::Fifo(p) => (Policy::Fifo, p),
            Self::Rr(p) => (Policy::Rr, p),
        }
    }
}

/// p-usher's allowed set A as read for the decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowedCpus {
    /// The online part of A; empty bounds nothing.
    Cpus(CpuSet),
    /// A could not be read. Never taken as empty.
    Unreadable,
}

/// The soft limits of the target process that bound a person.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TargetLimits {
    /// The soft values of `RLIMIT_NICE` (as the kernel prints it, `20 - nice`) and `RLIMIT_RTPRIO`.
    Soft {
        /// `Max nice priority`; unlimited counts as 40.
        nice: Value,
        /// `Max realtime priority`; unlimited counts as 99.
        rtprio: Value,
    },
    /// The limits could not be read, or lack one of the two. Never taken as a default.
    Unreadable,
}

impl TargetLimits {
    /// The two soft values of `limits`, or `Unreadable` when either line is absent.
    #[must_use]
    pub fn of(limits: &Limits) -> Self {
        match (limits.nice(), limits.rtprio()) {
            (Some(nice), Some(rtprio)) => Self::Soft { nice: nice.soft, rtprio: rtprio.soft },
            _ => Self::Unreadable,
        }
    }

    /// The soft nice and rtprio limits as numbers, unlimited counted as 40 and 99.
    fn soft(self) -> Result<(u64, u64), Refusal> {
        match self {
            Self::Soft { nice, rtprio } => Ok((nice.finite().unwrap_or(40), rtprio.finite().unwrap_or(99))),
            Self::Unreadable => Err(Refusal::LimitsUnreadable),
        }
    }
}

/// What the table needs of the host besides the thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// p-usher's allowed set.
    pub allowed: AllowedCpus,
    /// The online CPUs.
    pub online: CpuSet,
    /// The target process's soft limits.
    pub limits: TargetLimits,
}

/// The table's answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Decision {
    /// Allowed.
    Allowed,
    /// Refused, with the name of the row.
    Refused(Refusal),
}

/// How the service reports a refusal.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Class {
    /// `refused/not-allowed`.
    NotAllowed,
    /// `refused/invalid`.
    Invalid,
    /// `unavailable`: refused before acting for a reason on the daemon's side.
    Unavailable,
}

impl Class {
    /// Every class.
    pub const ALL: &[Class] = &[Self::NotAllowed, Self::Invalid, Self::Unavailable];

    /// The class whose word is `word`.
    #[must_use]
    pub fn from_word(word: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|c| c.as_str() == word)
    }

    /// The service's word for the class.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::NotAllowed => "refused/not-allowed",
            Self::Invalid => "refused/invalid",
            Self::Unavailable => "unavailable",
        }
    }
}

macro_rules! refusals {
    ($($(#[$doc:meta])* $variant:ident = $name:literal, $class:ident;)*) => {
        /// Why a change is refused, by the table or at the act. The names are stable.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum Refusal {
            $($(#[$doc])* $variant,)*
        }

        impl Refusal {
            /// Every refusal.
            pub const ALL: &[Refusal] = &[$(Self::$variant),*];

            /// The stable name, as logged.
            #[must_use]
            pub fn as_str(self) -> &'static str {
                match self {
                    $(Self::$variant => $name,)*
                }
            }

            /// The service's outcome class of this refusal.
            #[must_use]
            pub fn class(self) -> Class {
                match self {
                    $(Self::$variant => Class::$class,)*
                }
            }
        }
    };
}

refusals! {
    /// The account database did not answer while the person was resolved.
    AccountDatabaseUnavailable = "account_database_unavailable", Unavailable;
    /// The login is not well-formed, or the account database has no such account.
    PersonUnknown = "person_unknown", NotAllowed;
    /// The login's uid looks up to another name.
    PersonUidShared = "person_uid_shared", NotAllowed;
    /// The account is not in `user_group`, or that key names no group.
    PersonNotEntitled = "person_not_entitled", NotAllowed;
    /// The target is not a thread (an IRQ, a kernel parameter, a unit).
    AdminOnly = "admin_only", NotAllowed;
    /// The thread is a kernel thread.
    KernelThread = "kernel_thread", NotAllowed;
    /// One of the thread's four uids is not the person's.
    NotOwnThread = "not_own_thread", NotAllowed;
    /// The thread's policy is batch, idle, deadline or unknown.
    PolicyNotOffered = "policy_not_offered", Invalid;
    /// The affinity is empty or names a CPU that is not online.
    CpusNotOnline = "cpus_not_online", Invalid;
    /// The thread is realtime and A could not be read.
    AllowedSetUnreadable = "allowed_set_unreadable", Unavailable;
    /// A realtime result outside a nonempty A.
    RtOutsideAllowedSet = "rt_outside_allowed_set", NotAllowed;
    /// A value out of its range.
    InvalidValue = "invalid_value", Invalid;
    /// The target's limits could not be read.
    LimitsUnreadable = "limits_unreadable", Unavailable;
    /// A nice below what the limit allows.
    NiceBelowLimit = "nice_below_limit", NotAllowed;
    /// A realtime policy the limit does not permit.
    RtNotPermitted = "rt_not_permitted", NotAllowed;
    /// A realtime priority above the limit.
    RtPriorityOverLimit = "rt_priority_over_limit", NotAllowed;
    /// The act is an administrator's, and the person is neither root nor a member of `admin_group`.
    NotAdmin = "not_admin", NotAllowed;
    /// At the act: the IRQ does not exist.
    IrqGone = "irq_gone", Invalid;
    /// The change to revert is not the person's.
    NotOwnChange = "not_own_change", NotAllowed;
    /// A later change of the same knob on the same thread exists.
    NotLatestChange = "not_latest_change", Invalid;
    /// At the act: the thread's `stat` or `status`, or the online CPUs, could not be read.
    FactsUnreadable = "facts_unreadable", Unavailable;
    /// At the act: the thread is gone.
    ThreadGone = "thread_gone", Invalid;
    /// At the act: the thread is not the one of the call.
    TargetChanged = "target_changed", Invalid;
    /// At the act: the live value is not the call's `from`.
    ValueMoved = "value_moved", Invalid;
    /// At the act: the kernel refused; nothing changed.
    KernelRefused = "kernel_refused", NotAllowed;
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Whether `person_uid` may do `action` to `target`, given `facts`.
#[must_use]
pub fn decide(person_uid: u32, target: &ThreadFacts, action: &Action, facts: &Facts) -> Decision {
    decide_as(Role::Person(person_uid), target, action, facts)
}

/// Whether `role` may do `action` to `target`, given `facts`.
#[must_use]
pub fn decide_as(role: Role, target: &ThreadFacts, action: &Action, facts: &Facts) -> Decision {
    match check(role, target, action, facts) {
        Ok(()) => Decision::Allowed,
        Err(r) => Decision::Refused(r),
    }
}

fn refuse_if(cond: bool, refusal: Refusal) -> Result<(), Refusal> {
    if cond { Err(refusal) } else { Ok(()) }
}

fn check(role: Role, target: &ThreadFacts, action: &Action, facts: &Facts) -> Result<(), Refusal> {
    let current = target.scheduling;
    let person = match role {
        Role::Person(uid) => {
            let u = target.uids;
            refuse_if(target.kthread, Refusal::KernelThread)?;
            refuse_if([u.real, u.effective, u.saved, u.filesystem].iter().any(|&id| id != uid), Refusal::NotOwnThread)?;
            true
        }
        Role::Admin => false,
    };
    refuse_if(!matches!(current.policy, Policy::Other | Policy::Fifo | Policy::Rr), Refusal::PolicyNotOffered)?;
    match action {
        Action::SetAffinity(cpus) => {
            refuse_if(cpus.is_empty() || !cpus.difference(&facts.online).is_empty(), Refusal::CpusNotOnline)?;
            if !person || !current.policy.is_rt() {
                return Ok(());
            }
            match &facts.allowed {
                AllowedCpus::Unreadable => Err(Refusal::AllowedSetUnreadable),
                AllowedCpus::Cpus(a) => {
                    refuse_if(!a.is_empty() && !cpus.difference(a).is_empty(), Refusal::RtOutsideAllowedSet)
                }
            }
        }
        Action::SetNice(n) => {
            refuse_if(!(-20..=19).contains(n), Refusal::InvalidValue)?;
            if !person || *n >= current.nice {
                return Ok(());
            }
            let (nice_limit, _) = facts.limits.soft()?;
            refuse_if(u64::from((20 - n).unsigned_abs()) > nice_limit, Refusal::NiceBelowLimit)
        }
        Action::SetPolicy(NewPolicy::Other) => Ok(()),
        Action::SetPolicy(wanted @ (NewPolicy::Fifo(p) | NewPolicy::Rr(p))) => {
            refuse_if(!(1..=99).contains(p), Refusal::InvalidValue)?;
            if !person {
                return Ok(());
            }
            let (_, rt_limit) = facts.limits.soft()?;
            let a = match &facts.allowed {
                AllowedCpus::Unreadable => return Err(Refusal::AllowedSetUnreadable),
                AllowedCpus::Cpus(a) => a,
            };
            refuse_if(!a.is_empty() && !target.cpus.difference(a).is_empty(), Refusal::RtOutsideAllowedSet)?;
            let policy = if matches!(wanted, NewPolicy::Fifo(_)) { Policy::Fifo } else { Policy::Rr };
            refuse_if(policy != current.policy && rt_limit == 0, Refusal::RtNotPermitted)?;
            if current.policy.is_rt() && *p <= current.rt_priority {
                return Ok(());
            }
            refuse_if(u64::from(*p) > rt_limit, Refusal::RtPriorityOverLimit)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use p_roc::task::{Ids, Scheduling};

    const ME: u32 = 1000;

    fn cpus(list: &str) -> CpuSet {
        CpuSet::parse_list(list).unwrap()
    }

    fn ids(uid: u32) -> Ids {
        Ids { real: uid, effective: uid, saved: uid, filesystem: uid }
    }

    fn thread(policy: Policy, nice: i32) -> ThreadFacts {
        let rt_priority = if policy.is_rt() { 10 } else { 0 };
        ThreadFacts {
            tgid: 50,
            tid: 51,
            uids: ids(ME),
            start_time: 1234,
            stat_comm: "worker".into(),
            status_name: "worker".into(),
            scheduling: Scheduling { policy, rt_priority, nice },
            cpus: cpus("0-3"),
            kthread: false,
        }
    }

    /// Soft limits: nice down to 20 - `nice`, realtime up to `rtprio`.
    fn soft(nice: u64, rtprio: u64) -> TargetLimits {
        TargetLimits::Soft { nice: Value::Finite(nice), rtprio: Value::Finite(rtprio) }
    }

    fn facts(allowed: AllowedCpus) -> Facts {
        Facts { allowed, online: cpus("0-3"), limits: soft(10, 50) }
    }

    fn limited(limits: TargetLimits) -> Facts {
        Facts { limits, ..facts(a("")) }
    }

    fn a(list: &str) -> AllowedCpus {
        AllowedCpus::Cpus(cpus(list))
    }

    fn fifo(p: u8) -> Action {
        Action::SetPolicy(NewPolicy::Fifo(p))
    }

    fn answer(t: &ThreadFacts, action: Action, f: &Facts) -> Option<&'static str> {
        match decide(ME, t, &action, f) {
            Decision::Allowed => None,
            Decision::Refused(r) => Some(r.as_str()),
        }
    }

    #[test]
    fn each_row_answers_its_name() {
        let other = thread(Policy::Other, 0);
        let niced = thread(Policy::Other, 15);
        let rt = thread(Policy::Fifo, 0);
        let kernel = ThreadFacts { kthread: true, ..other.clone() };
        let foreign = ThreadFacts { uids: ids(1001), ..other.clone() };
        let batch = thread(Policy::Batch, 0);
        let iso = facts(a("2-3"));
        let open = facts(a(""));
        let blind = limited(TargetLimits::Unreadable);
        let set = Action::SetAffinity;
        let rows: &[(&str, &ThreadFacts, Action, &Facts, Option<&str>)] = &[
            ("T2", &kernel, Action::SetNice(5), &iso, Some("kernel_thread")),
            ("T3", &foreign, Action::SetNice(5), &iso, Some("not_own_thread")),
            ("T4", &batch, Action::SetNice(5), &iso, Some("policy_not_offered")),
            ("T5 empty", &other, set(CpuSet::new()), &iso, Some("cpus_not_online")),
            ("T5 offline", &other, set(cpus("3-4")), &iso, Some("cpus_not_online")),
            ("T6", &rt, set(cpus("2")), &facts(AllowedCpus::Unreadable), Some("allowed_set_unreadable")),
            ("T7", &rt, set(cpus("1-2")), &iso, Some("rt_outside_allowed_set")),
            ("T8", &rt, set(cpus("2-3")), &iso, None),
            ("T9", &other, Action::SetNice(20), &iso, Some("invalid_value")),
            ("T10", &other, Action::SetNice(19), &iso, None),
            ("T11", &other, Action::SetNice(-1), &blind, Some("limits_unreadable")),
            ("T12", &niced, Action::SetNice(9), &open, Some("nice_below_limit")),
            ("T13", &niced, Action::SetNice(10), &open, None),
            ("T14", &rt, Action::SetPolicy(NewPolicy::Other), &iso, None),
            ("T15", &other, Action::SetPolicy(NewPolicy::Rr(100)), &iso, Some("invalid_value")),
            ("T15 zero", &other, fifo(0), &iso, Some("invalid_value")),
            ("T16 limits", &other, fifo(5), &blind, Some("limits_unreadable")),
            ("T16 A", &other, fifo(5), &facts(AllowedCpus::Unreadable), Some("allowed_set_unreadable")),
            ("T17", &other, fifo(5), &iso, Some("rt_outside_allowed_set")),
            ("T18", &other, fifo(5), &limited(soft(0, 0)), Some("rt_not_permitted")),
            ("T19", &rt, fifo(5), &limited(soft(0, 0)), None),
            ("T20", &other, fifo(51), &open, Some("rt_priority_over_limit")),
            ("T21", &other, fifo(50), &open, None),
        ];
        for (row, t, action, f, want) in rows {
            assert_eq!(answer(t, action.clone(), f), *want, "{row}");
        }
    }

    #[test]
    fn at_rtprio_zero_a_realtime_thread_may_lower_but_not_switch() {
        let rt = thread(Policy::Fifo, 0);
        let zero = limited(soft(0, 0));
        assert_eq!(answer(&rt, fifo(5), &zero), None);
        assert_eq!(answer(&rt, Action::SetPolicy(NewPolicy::Rr(5)), &zero), Some("rt_not_permitted"));
    }

    #[test]
    fn a_realtime_raise_stops_at_the_soft_limit() {
        let rt = thread(Policy::Fifo, 0);
        assert_eq!(answer(&rt, fifo(50), &limited(soft(0, 50))), None);
        assert_eq!(answer(&rt, fifo(51), &limited(soft(0, 50))), Some("rt_priority_over_limit"));
    }

    #[test]
    fn unlimited_counts_as_99_and_40() {
        let all = limited(TargetLimits::Soft { nice: Value::Unlimited, rtprio: Value::Unlimited });
        assert_eq!(answer(&thread(Policy::Other, 0), Action::SetNice(-20), &all), None);
        assert_eq!(answer(&thread(Policy::Other, 0), fifo(99), &all), None);
    }

    #[test]
    fn unreadable_limits_refuse_only_what_they_bound() {
        let blind = limited(TargetLimits::Unreadable);
        let (other, rt) = (thread(Policy::Other, 0), thread(Policy::Fifo, 0));
        assert_eq!(answer(&other, Action::SetNice(-1), &blind), Some("limits_unreadable"));
        assert_eq!(answer(&other, fifo(5), &blind), Some("limits_unreadable"));
        assert_eq!(answer(&other, Action::SetNice(1), &blind), None);
        assert_eq!(answer(&rt, Action::SetPolicy(NewPolicy::Other), &blind), None);
        assert_eq!(answer(&rt, Action::SetAffinity(cpus("0-1")), &blind), None);
    }

    #[test]
    fn limits_lacking_a_line_are_unreadable() {
        let only_nice = p_roc::limits::parse("Limit Soft Limit Hard Limit Units\nMax nice priority 0 0\n").unwrap();
        assert_eq!(TargetLimits::of(&only_nice), TargetLimits::Unreadable);
    }

    #[test]
    fn a_kernel_thread_of_someone_else_is_a_kernel_thread() {
        let t = ThreadFacts { kthread: true, uids: ids(0), ..thread(Policy::Other, 0) };
        assert_eq!(answer(&t, Action::SetNice(5), &facts(a(""))), Some("kernel_thread"));
    }

    #[test]
    fn a_saved_or_filesystem_uid_of_someone_else_is_not_own() {
        let mine = thread(Policy::Other, 0);
        for uids in [Ids { saved: 0, ..ids(ME) }, Ids { filesystem: 0, ..ids(ME) }] {
            let t = ThreadFacts { uids, ..mine.clone() };
            assert_eq!(answer(&t, Action::SetNice(5), &facts(a(""))), Some("not_own_thread"), "{uids:?}");
        }
    }

    #[test]
    fn the_allowed_set_bounds_only_a_realtime_thread_and_only_when_read() {
        let anywhere = || Action::SetAffinity(cpus("0-3"));
        let fifo = thread(Policy::Fifo, 0);
        assert_eq!(answer(&fifo, anywhere(), &facts(a(""))), None);
        assert_eq!(answer(&fifo, anywhere(), &facts(AllowedCpus::Unreadable)), Some("allowed_set_unreadable"));
        let other = thread(Policy::Other, 0);
        assert_eq!(answer(&other, anywhere(), &facts(a("2-3"))), None);
        assert_eq!(answer(&other, anywhere(), &facts(AllowedCpus::Unreadable)), None);
    }

    #[test]
    fn nice_equal_to_the_current_one_is_allowed() {
        assert_eq!(answer(&thread(Policy::Other, 5), Action::SetNice(5), &facts(a(""))), None);
    }

    #[test]
    fn every_name_is_distinct_and_has_its_class() {
        let names: std::collections::HashSet<_> = Refusal::ALL.iter().map(|r| r.as_str()).collect();
        assert_eq!(names.len(), Refusal::ALL.len());
        assert_eq!(Refusal::NotOwnThread.class().as_str(), "refused/not-allowed");
        assert_eq!(Refusal::PolicyNotOffered.class().as_str(), "refused/invalid");
        assert_eq!(Refusal::AllowedSetUnreadable.class().as_str(), "unavailable");
        assert_eq!(Refusal::AccountDatabaseUnavailable.class().as_str(), "unavailable");
        for r in [Refusal::PersonUnknown, Refusal::PersonUidShared, Refusal::PersonNotEntitled] {
            assert_eq!(r.class().as_str(), "refused/not-allowed", "{r}");
        }
    }

    #[test]
    fn every_class_word_reads_back_as_its_class() {
        for r in Refusal::ALL {
            assert_eq!(Class::from_word(r.class().as_str()), Some(r.class()), "{r}");
        }
        assert_eq!(Refusal::FactsUnreadable.class(), Class::Unavailable);
        assert_eq!(Class::from_word("refused"), None);
    }
}
