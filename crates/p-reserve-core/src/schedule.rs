//! When a pair is due, and what holds a due run back.
//!
//! The schedule prefers a quiet moment and forces a run past a maximum age; gates for the network, the power and an
//! unreachable target hold a run back, forced or not. Both questions are answered here once: [`Policy::due`] from the
//! ledger, [`Policy::holds`] from the machine. Nothing here starts a job, reads a clock or writes a file.
//!
//! A gate that is not configured is not asked. A gate that is asked and gets no clear answer holds the run: every
//! gate defaults to defer on ambiguous input.

use std::time::{Duration, SystemTime};

use crate::ledger::Entry;
use crate::outcome::Outcome;
use crate::platform::Platform;

/// How long after a run that stored nothing the schedule leaves its pair alone.
pub const RETRY_AFTER: Duration = Duration::from_secs(3600);

/// The schedule and its gates.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Policy {
    /// A pair is due this long after its last snapshot.
    pub every: Duration,
    /// Past this age of the last snapshot a quiet moment is no longer waited for.
    pub max_age: Duration,
    /// The quiet moment: no input for this long. `None` asks for none.
    pub idle_for: Option<Duration>,
    /// Run only on external power.
    pub external_power: bool,
    /// Run only with a network.
    pub network: bool,
    /// Run only when the target answers.
    pub reachable: bool,
}

/// Whether a pair's turn has come.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Due {
    /// Not before `next`.
    Later { next: SystemTime },
    /// Now. `forced`: the last snapshot is past the maximum age, or there is none.
    Now { forced: bool },
}

/// What holds back a run that is due. The names are the codes front ends read; they name no platform.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hold {
    Offline,
    NetworkUnknown,
    OnBattery,
    PowerUnknown,
    TargetUnreachable,
    TargetUnknown,
    NotIdle,
    IdleUnknown,
    /// Another writing job holds the repository.
    Busy,
}

impl Hold {
    pub const ALL: [Hold; 9] = [
        Hold::Offline,
        Hold::NetworkUnknown,
        Hold::OnBattery,
        Hold::PowerUnknown,
        Hold::TargetUnreachable,
        Hold::TargetUnknown,
        Hold::NotIdle,
        Hold::IdleUnknown,
        Hold::Busy,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Hold::Offline => "offline",
            Hold::NetworkUnknown => "network-unknown",
            Hold::OnBattery => "on-battery",
            Hold::PowerUnknown => "power-unknown",
            Hold::TargetUnreachable => "target-unreachable",
            Hold::TargetUnknown => "target-unknown",
            Hold::NotIdle => "not-idle",
            Hold::IdleUnknown => "idle-unknown",
            Hold::Busy => "busy",
        }
    }
}

impl Policy {
    /// Whether the pair with ledger entry `entry` is due at `now`. `gave_up` is when the caller last saw a job for
    /// the pair end without a snapshot and without an entry that says so (a cancelled one).
    ///
    /// A last snapshot dated after `now` (a clock that was set back) is due: one run too many costs little, and
    /// waiting for the clock to catch up could cost weeks.
    pub fn due(&self, now: SystemTime, entry: Option<&Entry>, gave_up: Option<SystemTime>) -> Due {
        let last_success = entry.and_then(|e| e.last_success);
        // `None` for no snapshot and for one from the future.
        let age = last_success.and_then(|at| now.duration_since(at).ok());
        if let (Some(at), Some(age)) = (last_success, age)
            && age < self.every
        {
            return Due::Later { next: at + self.every };
        }
        let failed = entry
            .filter(|e| e.last_outcome.is_some_and(|o| !o.stored_snapshot() && o != Outcome::Deferred))
            .and_then(|e| e.last_attempt);
        let recent = [failed, gave_up]
            .into_iter()
            .flatten()
            .filter(|at| now.duration_since(*at).is_ok_and(|since| since < RETRY_AFTER))
            .max();
        if let Some(at) = recent {
            return Due::Later { next: at + RETRY_AFTER };
        }
        let forced = match last_success {
            None => true,
            Some(_) => age.is_some_and(|age| age >= self.max_age),
        };
        Due::Now { forced }
    }

    /// Everything that holds a due run back; empty means run. `target` answers whether the target can be reached and
    /// is asked only where that gate is configured and the network gate, if any, did not already say no. A forced run
    /// does not wait for a quiet moment; it passes the other gates like any run.
    pub fn holds(&self, forced: bool, platform: &dyn Platform, target: impl FnOnce() -> Option<bool>) -> Vec<Hold> {
        let mut holds = Vec::new();
        let mut gate = |answer: Option<bool>, no: Hold, unknown: Hold| match answer {
            Some(true) => {}
            Some(false) => holds.push(no),
            None => holds.push(unknown),
        };
        let network = self.network.then(|| platform.network());
        if let Some(answer) = network {
            gate(answer, Hold::Offline, Hold::NetworkUnknown);
        }
        if self.external_power {
            gate(platform.external_power(), Hold::OnBattery, Hold::PowerUnknown);
        }
        if self.reachable && matches!(network, None | Some(Some(true))) {
            gate(target(), Hold::TargetUnreachable, Hold::TargetUnknown);
        }
        if let Some(quiet) = self.idle_for
            && !forced
        {
            gate(platform.idle().map(|idle| idle >= quiet), Hold::NotIdle, Hold::IdleUnknown);
        }
        holds
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::{Ledger, Pair, Run};
    use crate::platform::Fixed;

    const HOUR: Duration = Duration::from_secs(3600);
    const MINUTE: Duration = Duration::from_secs(60);

    fn policy() -> Policy {
        Policy {
            every: 24 * HOUR,
            max_age: 48 * HOUR,
            idle_for: Some(10 * MINUTE),
            external_power: true,
            network: true,
            reachable: true,
        }
    }

    fn t(hours: u32) -> SystemTime {
        SystemTime::UNIX_EPOCH + (1000 + hours) * HOUR
    }

    fn entry(runs: &[(Run, u32)]) -> Entry {
        let (pair, mut ledger) = (Pair::new("a", "b"), Ledger::default());
        for (run, at) in runs {
            ledger.record(pair.clone(), *run, t(*at));
        }
        *ledger.entry(&pair).unwrap()
    }

    const QUIET: Fixed = Fixed { idle: Some(HOUR), external_power: Some(true), network: Some(true) };

    #[test]
    fn a_pair_is_due_a_while_after_its_last_snapshot_and_forced_past_the_maximum_age() {
        let done = entry(&[(Run::stored(1, 0), 0)]);
        assert_eq!(policy().due(t(23), Some(&done), None), Due::Later { next: t(24) });
        assert_eq!(policy().due(t(24), Some(&done), None), Due::Now { forced: false });
        assert_eq!(policy().due(t(48), Some(&done), None), Due::Now { forced: true });
        // never backed up: there is nothing a quiet moment could be traded against
        assert_eq!(policy().due(t(0), None, None), Due::Now { forced: true });
        // a snapshot with unreadable files is a snapshot
        let incomplete = entry(&[(Run::stored(1, 3), 0)]);
        assert_eq!(policy().due(t(1), Some(&incomplete), None), Due::Later { next: t(24) });
    }

    #[test]
    fn a_run_that_stored_nothing_is_not_repeated_at_once() {
        let failed = entry(&[(Run::stored(1, 0), 0), (Run::ended(Outcome::Failed), 30)]);
        assert_eq!(policy().due(t(30), Some(&failed), None), Due::Later { next: t(31) });
        assert_eq!(policy().due(t(31), Some(&failed), None), Due::Now { forced: false });
        // a cancelled job leaves no entry; the caller says when it saw it
        let done = entry(&[(Run::stored(1, 0), 0)]);
        assert_eq!(policy().due(t(30), Some(&done), Some(t(30))), Due::Later { next: t(31) });
    }

    #[test]
    fn a_snapshot_from_the_future_does_not_stop_the_schedule() {
        let done = entry(&[(Run::stored(1, 0), 500)]);
        assert_eq!(policy().due(t(0), Some(&done), None), Due::Now { forced: false });
    }

    #[test]
    fn every_gate_holds_a_run_on_no_and_on_no_answer() {
        let policy = policy();
        assert_eq!(policy.holds(false, &QUIET, || Some(true)), []);
        let busy = Fixed { idle: Some(MINUTE), external_power: Some(false), network: Some(true) };
        assert_eq!(
            policy.holds(false, &busy, || Some(false)),
            [Hold::OnBattery, Hold::TargetUnreachable, Hold::NotIdle]
        );
        let silent = Fixed { idle: None, external_power: None, network: None };
        assert_eq!(
            policy.holds(false, &silent, || panic!("no network answer, no probe")),
            [Hold::NetworkUnknown, Hold::PowerUnknown, Hold::IdleUnknown]
        );
        assert_eq!(policy.holds(false, &QUIET, || None), [Hold::TargetUnknown]);
        let offline = Fixed { network: Some(false), ..QUIET };
        assert_eq!(policy.holds(false, &offline, || panic!("offline, no probe")), [Hold::Offline]);
    }

    #[test]
    fn a_forced_run_waits_for_no_quiet_moment_and_still_passes_the_other_gates() {
        let policy = policy();
        let busy = Fixed { idle: Some(Duration::ZERO), ..QUIET };
        assert_eq!(policy.holds(true, &busy, || Some(true)), []);
        let on_battery = Fixed { external_power: Some(false), ..busy };
        assert_eq!(policy.holds(true, &on_battery, || Some(true)), [Hold::OnBattery]);
    }

    #[test]
    fn a_gate_that_is_not_configured_is_not_asked() {
        let none = Policy { idle_for: None, external_power: false, network: false, reachable: false, ..policy() };
        let silent = Fixed { idle: None, external_power: None, network: None };
        assert_eq!(none.holds(false, &silent, || panic!("not configured")), []);
    }
}
