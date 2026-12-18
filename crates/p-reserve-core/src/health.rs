//! The health of every declared pair, in one place.
//!
//! `preserve health`, a tray icon and a metric read [`Health`]; none of them
//! combines a freshness band and an outcome on its own.
//!
//! The rule, per pair: the level is the loudest of
//! - the freshness band: `Pending` and `Fresh` are ok, `Overdue` a warning,
//!   `Stale` critical;
//! - the outcome of the last run ([`Outcome::level`]): `Incomplete` and every
//!   failure are warnings, `Ok` and `Deferred` are ok;
//! - the files the last successful run could not read: any is a warning;
//! - on a Mac, what the last snapshot holds ([`Health::judging_snapshot_counts`]): none, or far fewer files than the
//!   one before, is a warning. On a host the counts are shown and judge nothing.
//!
//! So an `incomplete` snapshot counts for freshness and is never `ok`; a
//! failed run keeps the pair a warning until its age makes it critical; and
//! repeating a failure does not raise it.
//!
//! Per target ([`Health::with_targets`]): a prune, check or restore test whose last record is a failure is a warning,
//! which no backup lifts. One that was never run, or was only skipped, is none.

use std::time::SystemTime;

use serde::Serialize;

use crate::freshness::{Freshness, Thresholds};
use crate::ledger::{Cause, Ledger, Pair};
use crate::maintenance::{Maintenance, MaintenanceCause, MaintenanceResult};
use crate::outcome::{Level, Outcome};

/// Why a pair is above `ok`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Reason {
    Overdue,
    Stale,
    /// The last run ended in this outcome, which is not `ok`.
    LastRun(Outcome),
    /// The last run began and never ended (found at the next start).
    Interrupted,
    /// The last run failed for a cause that says what to do about it (not `interrupted`, which has its own).
    Cause(Cause),
    /// The last successful run could not read this many files.
    Unreadable(u64),
    /// The pair is declared but the ledger has no record of it.
    NeverRun,
    /// The limits that judge the pair are stated elsewhere and could not be had, so it is judged by others.
    LimitsUnknown,
    /// On a Mac: the last snapshot holds no file.
    EmptySnapshot,
    /// On a Mac: the last snapshot holds fewer than half the files of the one before. It ends with the next snapshot
    /// that does not shrink again.
    SnapshotShrank,
}

/// The fewest files the snapshot before must have held for a drop to be a warning: below it a count says little.
pub const SHRANK_FROM: u64 = 100;

/// What the last successful snapshot of a pair holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub struct LastSnapshot {
    pub files: u64,
    pub bytes: u64,
    /// The files of the success before, where the ledger has them.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub previous_files: Option<u64>,
}

/// One pair's health.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct PairHealth {
    pub source: String,
    pub target: String,
    pub level: Level,
    pub freshness: Freshness,
    pub last_outcome: Option<Outcome>,
    /// Seconds since the Unix epoch of the last success.
    pub last_success: Option<u64>,
    pub last_added_bytes: u64,
    pub unreadable: u64,
    /// Absent where the ledger has no count (a success from before the counts were kept).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_snapshot: Option<LastSnapshot>,
    pub reasons: Vec<Reason>,
}

/// How one job that keeps a target in order last ended.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TaskHealth {
    /// Seconds since the Unix epoch of the record.
    pub at: u64,
    pub result: MaintenanceResult,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub last_success: Option<u64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub cause: Option<MaintenanceCause>,
}

/// Why a target is above `ok`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum TargetReason {
    PruneFailed,
    CheckFailed,
    VerifyFailed,
}

/// One target's health: the jobs that keep its repository in order. A job that was never recorded is left out.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TargetHealth {
    pub target: String,
    pub level: Level,
    pub reasons: Vec<TargetReason>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub prune: Option<TaskHealth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub check: Option<TaskHealth>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub verify: Option<TaskHealth>,
}

impl TargetHealth {
    pub fn of(ledger: &Ledger, target: &str) -> TargetHealth {
        let seconds = |at: SystemTime| at.duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_secs());
        let task = |task| {
            ledger.maintenance(target, task).map(|e| TaskHealth {
                at: seconds(e.last_run),
                result: e.result,
                last_success: e.last_success.map(seconds),
                cause: e.cause,
            })
        };
        let (prune, check, verify) = (task(Maintenance::Prune), task(Maintenance::Check), task(Maintenance::Verify));
        let reasons: Vec<TargetReason> = [
            (&prune, TargetReason::PruneFailed),
            (&check, TargetReason::CheckFailed),
            (&verify, TargetReason::VerifyFailed),
        ]
        .into_iter()
        .filter(|(task, _)| task.as_ref().is_some_and(|t| t.result == MaintenanceResult::Failed))
        .map(|(_, reason)| reason)
        .collect();
        let level = if reasons.is_empty() { Level::Ok } else { Level::Warning };
        TargetHealth { target: target.to_owned(), level, reasons, prune, check, verify }
    }
}

/// The health of all pairs and targets and the worst level among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Health {
    pub level: Level,
    pub pairs: Vec<PairHealth>,
    pub targets: Vec<TargetHealth>,
}

impl Health {
    /// The exit code of `preserve health`: 0 ok, 1 warnings, 2 critical.
    pub fn exit_code(&self) -> u8 {
        self.level.exit_code()
    }

    /// With the health of `targets`, which are the declared ones.
    pub fn with_targets<'a>(mut self, ledger: &Ledger, targets: impl IntoIterator<Item = &'a str>) -> Health {
        self.targets = targets.into_iter().map(|target| TargetHealth::of(ledger, target)).collect();
        self.level = self.targets.iter().map(|target| target.level).fold(self.level, Level::max);
        self
    }

    /// On a Mac the files of the last snapshot judge it: none is `empty-snapshot`, fewer than half of the snapshot
    /// before (which held at least [`SHRANK_FROM`]) is `snapshot-shrank`, each a warning. A pair with no count is
    /// not judged. A host does not call this.
    pub fn judging_snapshot_counts(mut self) -> Health {
        for pair in &mut self.pairs {
            let Some(held) = pair.last_snapshot else { continue };
            if held.files == 0 {
                pair.level = pair.level.max(Level::Warning);
                pair.reasons.push(Reason::EmptySnapshot);
            }
            if held.previous_files.is_some_and(|before| before >= SHRANK_FROM && held.files.saturating_mul(2) < before)
            {
                pair.level = pair.level.max(Level::Warning);
                pair.reasons.push(Reason::SnapshotShrank);
            }
        }
        self.level = self.pairs.iter().map(|pair| pair.level).fold(self.level, Level::max);
        self
    }

    /// The pairs were judged by limits that stand in for ones that could not be had: no pair is `ok` on them.
    pub fn limits_unknown(mut self) -> Health {
        for pair in &mut self.pairs {
            pair.level = pair.level.max(Level::Warning);
            pair.reasons.push(Reason::LimitsUnknown);
        }
        self.level = self.pairs.iter().map(|pair| pair.level).fold(self.level, Level::max);
        self
    }
}

/// The health of `pairs`, which are the declared ones, each with its own
/// limits (a pair on a weekly schedule is not judged by a daily one). A
/// declared pair the ledger has not seen is stale; a ledger pair that is not
/// declared is not reported (it is on its way out, see [`Ledger::retain`]).
pub fn assess<'a>(
    ledger: &Ledger,
    pairs: impl IntoIterator<Item = (&'a Pair, &'a Thresholds)>,
    now: SystemTime,
) -> Health {
    let pairs: Vec<PairHealth> =
        pairs.into_iter().map(|(pair, limits)| assess_pair(ledger, pair, now, limits)).collect();
    let level = pairs.iter().map(|pair| pair.level).max().unwrap_or(Level::Ok);
    Health { level, pairs, targets: Vec::new() }
}

fn assess_pair(ledger: &Ledger, pair: &Pair, now: SystemTime, limits: &Thresholds) -> PairHealth {
    let entry = ledger.entry(pair).copied();
    let known = entry.unwrap_or_default();
    let freshness = ledger.freshness(pair, now, limits);
    let mut reasons = Vec::new();
    let mut level = Level::Ok;
    let mut raise = |to: Level, reason: Reason| {
        level = level.max(to);
        reasons.push(reason);
    };
    match freshness {
        Freshness::Pending | Freshness::Fresh => {}
        Freshness::Overdue => raise(Level::Warning, Reason::Overdue),
        Freshness::Stale => raise(Level::Critical, Reason::Stale),
    }
    match known.last_outcome {
        None => raise(Level::Ok, Reason::NeverRun),
        Some(outcome) if outcome.level() > Level::Ok => raise(outcome.level(), Reason::LastRun(outcome)),
        Some(_) => {}
    }
    if known.last_cause == Some(Cause::Interrupted) {
        raise(Level::Warning, Reason::Interrupted);
    }
    if let Some(cause) = known.last_cause.filter(|cause| *cause != Cause::Interrupted) {
        raise(Level::Warning, Reason::Cause(cause));
    }
    if known.last_unreadable > 0 {
        raise(Level::Warning, Reason::Unreadable(known.last_unreadable));
    }
    PairHealth {
        source: pair.source.clone(),
        target: pair.target.clone(),
        level,
        freshness,
        last_outcome: known.last_outcome,
        last_success: known
            .last_success
            .and_then(|at| at.duration_since(SystemTime::UNIX_EPOCH).ok())
            .map(|d| d.as_secs()),
        last_added_bytes: known.last_added_bytes,
        unreadable: known.last_unreadable,
        last_snapshot: known.last_snapshot.map(|held| LastSnapshot {
            files: held.files,
            bytes: held.bytes,
            previous_files: known.previous_files,
        }),
        reasons,
    }
}

#[cfg(test)]
mod tests {
    use std::time::Duration;

    use super::*;
    use crate::ledger::Run;

    const HOUR: Duration = Duration::from_secs(3600);

    fn limits() -> Thresholds {
        Thresholds { fresh_within: 2 * HOUR, stale_after: 48 * HOUR, first_run_grace: HOUR }
    }

    fn t(hours: u32) -> SystemTime {
        SystemTime::UNIX_EPOCH + hours * HOUR
    }

    fn pair() -> Pair {
        Pair::new("home", "offsite")
    }

    fn health(ledger: &Ledger, now: SystemTime) -> PairHealth {
        assess(ledger, [(&pair(), &limits())], now).pairs.remove(0)
    }

    #[test]
    fn a_clean_fresh_pair_is_ok() {
        let mut ledger = Ledger::default();
        ledger.record(pair(), Run::stored(1, 0), t(0));
        let h = health(&ledger, t(1));
        assert_eq!((h.level, h.reasons.is_empty()), (Level::Ok, true));
    }

    #[test]
    fn an_incomplete_snapshot_counts_for_freshness_but_is_a_warning_with_its_count() {
        let mut ledger = Ledger::default();
        ledger.record(pair(), Run::stored(1, 12), t(0));
        let h = health(&ledger, t(1));
        assert_eq!(h.freshness, Freshness::Fresh);
        assert_eq!(h.level, Level::Warning);
        assert_eq!(h.unreadable, 12);
        assert_eq!(h.reasons, vec![Reason::LastRun(Outcome::Incomplete), Reason::Unreadable(12)]);
        let whole = assess(&ledger, [(&pair(), &limits())], t(1));
        assert_eq!(whole.exit_code(), 1);
    }

    #[test]
    fn a_failure_is_a_warning_until_its_age_makes_it_critical_and_repeating_does_not_raise_it() {
        let mut ledger = Ledger::default();
        ledger.record(pair(), Run::stored(1, 0), t(0));
        for hour in 1..=40 {
            ledger.record(pair(), Run::ended(Outcome::Failed), t(hour));
        }
        assert_eq!(health(&ledger, t(40)).level, Level::Warning);
        assert_eq!(health(&ledger, t(49)).level, Level::Critical);
    }

    #[test]
    fn overdue_is_a_warning_and_stale_is_critical() {
        let mut ledger = Ledger::default();
        ledger.record(pair(), Run::stored(1, 0), t(0));
        assert_eq!(health(&ledger, t(3)).level, Level::Warning);
        assert_eq!(health(&ledger, t(3)).reasons, vec![Reason::Overdue]);
        assert_eq!(health(&ledger, t(49)).level, Level::Critical);
    }

    #[test]
    fn a_declared_pair_the_ledger_never_saw_is_critical_and_an_undeclared_one_is_not_reported() {
        let mut ledger = Ledger::default();
        ledger.record(Pair::new("other", "offsite"), Run::stored(1, 0), t(0));
        let h = assess(&ledger, [(&pair(), &limits())], t(0));
        assert_eq!(h.pairs.len(), 1);
        assert_eq!(h.level, Level::Critical);
        assert_eq!(h.pairs[0].reasons, vec![Reason::Stale, Reason::NeverRun]);
        assert_eq!(assess(&ledger, [], t(0)).level, Level::Ok);
    }

    #[test]
    fn a_pair_that_never_succeeded_is_critical_past_its_grace_whatever_attempts_follow() {
        let mut ledger = Ledger::default();
        // an attempt every hour for two days, deferred and failed: no success
        for hour in 0..48 {
            let outcome = if hour % 2 == 0 { Outcome::Deferred } else { Outcome::Failed };
            ledger.record(pair(), Run::ended(outcome), t(hour));
            let h = health(&ledger, t(hour));
            assert_ne!(h.freshness, Freshness::Fresh, "hour {hour}");
            assert_ne!(h.freshness, Freshness::Overdue, "hour {hour}");
            // the grace period runs from the first attempt only: a recent attempt does not extend it
            let expected = if hour == 0 { Level::Ok } else { Level::Critical };
            assert_eq!(h.level, expected, "hour {hour}");
        }
        // only a success moves it
        ledger.record(pair(), Run::stored(1, 0), t(48));
        assert_eq!(health(&ledger, t(48)).freshness, Freshness::Fresh);
    }

    #[test]
    fn each_pair_is_judged_by_its_own_limits() {
        let mut ledger = Ledger::default();
        let (daily, weekly) = (Pair::new("daily", "x"), Pair::new("weekly", "x"));
        ledger.record(daily.clone(), Run::stored(1, 0), t(0));
        ledger.record(weekly.clone(), Run::stored(1, 0), t(0));
        let week = Thresholds { fresh_within: 8 * 24 * HOUR, stale_after: 14 * 24 * HOUR, first_run_grace: HOUR };
        let h = assess(&ledger, [(&daily, &limits()), (&weekly, &week)], t(72));
        assert_eq!((h.pairs[0].level, h.pairs[1].level), (Level::Critical, Level::Ok));
    }

    #[test]
    fn deferred_alone_is_not_a_problem_while_the_grace_period_runs() {
        let mut ledger = Ledger::default();
        ledger.record(pair(), Run::ended(Outcome::Deferred), t(0));
        let h = health(&ledger, t(0));
        assert_eq!((h.freshness, h.level), (Freshness::Pending, Level::Ok));
    }

    #[test]
    fn the_worst_pair_sets_the_level() {
        let mut ledger = Ledger::default();
        let (a, b) = (Pair::new("a", "x"), Pair::new("b", "x"));
        ledger.record(a.clone(), Run::stored(1, 0), t(0));
        ledger.record(b.clone(), Run::stored(1, 1), t(0));
        assert_eq!(assess(&ledger, [(&a, &limits()), (&b, &limits())], t(1)).level, Level::Warning);
    }
}
