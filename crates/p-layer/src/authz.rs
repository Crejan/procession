//! The authorization table for a person tuning a thread: [`decide`], a pure function of what was already read.
//! The person is a resolved uid; the target is p-roc's [`ThreadFacts`]. Rows are tried in order, the first refusal
//! wins. A target other than a thread cannot be expressed here, so the row for it (`admin_only`) has no code.
//!
//! Strict interim, waiting on a decision about the limits: a nice below the current one is refused
//! (`nice_below_limit`, as under a soft `RLIMIT_NICE` of 0), and every FIFO or RR setting is refused
//! (`rt_not_permitted`, as under a soft `RLIMIT_RTPRIO` of 0). No revert action.

use p_roc::task::ThreadFacts;
use p_roc::{CpuSet, Policy};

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

/// p-usher's allowed set A as read for the decision.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowedCpus {
    /// The online part of A; empty bounds nothing.
    Cpus(CpuSet),
    /// A could not be read. Never taken as empty.
    Unreadable,
}

/// What the table needs of the host besides the thread.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Facts {
    /// p-usher's allowed set.
    pub allowed: AllowedCpus,
    /// The online CPUs.
    pub online: CpuSet,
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
    /// The change to revert is not the person's.
    NotOwnChange = "not_own_change", NotAllowed;
    /// A later change of the same knob on the same thread exists.
    NotLatestChange = "not_latest_change", Invalid;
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
    match check(person_uid, target, action, facts) {
        Ok(()) => Decision::Allowed,
        Err(r) => Decision::Refused(r),
    }
}

fn refuse_if(cond: bool, refusal: Refusal) -> Result<(), Refusal> {
    if cond { Err(refusal) } else { Ok(()) }
}

fn check(person_uid: u32, target: &ThreadFacts, action: &Action, facts: &Facts) -> Result<(), Refusal> {
    let u = target.uids;
    let current = target.scheduling;
    refuse_if(target.kthread, Refusal::KernelThread)?;
    refuse_if([u.real, u.effective, u.saved, u.filesystem].iter().any(|&id| id != person_uid), Refusal::NotOwnThread)?;
    refuse_if(!matches!(current.policy, Policy::Other | Policy::Fifo | Policy::Rr), Refusal::PolicyNotOffered)?;
    match action {
        Action::SetAffinity(cpus) => {
            refuse_if(cpus.is_empty() || !cpus.difference(&facts.online).is_empty(), Refusal::CpusNotOnline)?;
            if !current.policy.is_rt() {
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
            refuse_if(*n < current.nice, Refusal::NiceBelowLimit)
        }
        Action::SetPolicy(NewPolicy::Other) => Ok(()),
        Action::SetPolicy(NewPolicy::Fifo(p) | NewPolicy::Rr(p)) => {
            refuse_if(!(1..=99).contains(p), Refusal::InvalidValue)?;
            Err(Refusal::RtNotPermitted)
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

    fn facts(allowed: AllowedCpus) -> Facts {
        Facts { allowed, online: cpus("0-3") }
    }

    fn a(list: &str) -> AllowedCpus {
        AllowedCpus::Cpus(cpus(list))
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
        let fifo = thread(Policy::Fifo, 0);
        let kernel = ThreadFacts { kthread: true, ..other.clone() };
        let foreign = ThreadFacts { uids: ids(1001), ..other.clone() };
        let batch = thread(Policy::Batch, 0);
        let iso = facts(a("2-3"));
        let set = Action::SetAffinity;
        let rows: &[(&str, &ThreadFacts, Action, &Facts, Option<&str>)] = &[
            ("T2", &kernel, Action::SetNice(5), &iso, Some("kernel_thread")),
            ("T3", &foreign, Action::SetNice(5), &iso, Some("not_own_thread")),
            ("T4", &batch, Action::SetNice(5), &iso, Some("policy_not_offered")),
            ("T5 empty", &other, set(CpuSet::new()), &iso, Some("cpus_not_online")),
            ("T5 offline", &other, set(cpus("3-4")), &iso, Some("cpus_not_online")),
            ("T6", &fifo, set(cpus("2")), &facts(AllowedCpus::Unreadable), Some("allowed_set_unreadable")),
            ("T7", &fifo, set(cpus("1-2")), &iso, Some("rt_outside_allowed_set")),
            ("T8", &fifo, set(cpus("2-3")), &iso, None),
            ("T9", &other, Action::SetNice(20), &iso, Some("invalid_value")),
            ("T10", &other, Action::SetNice(19), &iso, None),
            ("T12 interim", &other, Action::SetNice(-1), &iso, Some("nice_below_limit")),
            ("T14", &fifo, Action::SetPolicy(NewPolicy::Other), &iso, None),
            ("T15", &other, Action::SetPolicy(NewPolicy::Rr(100)), &iso, Some("invalid_value")),
            ("T15 zero", &other, Action::SetPolicy(NewPolicy::Fifo(0)), &iso, Some("invalid_value")),
            ("T18 interim", &fifo, Action::SetPolicy(NewPolicy::Fifo(1)), &iso, Some("rt_not_permitted")),
        ];
        for (row, t, action, f, want) in rows {
            assert_eq!(answer(t, action.clone(), f), *want, "{row}");
        }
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
    }
}
