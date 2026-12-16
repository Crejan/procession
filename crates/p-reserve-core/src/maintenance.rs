//! What keeps a repository in order, as the ledger knows it: how the last prune, check and restore test of a target
//! ended, why, and when the next one is due.
//!
//! A [`MaintenanceCause`] is a word of a fixed list and nothing else can be made into one: it is what the ledger, the
//! daemon's socket and its log carry in place of an engine's words, which may name a file of a snapshot.

use std::time::{Duration, SystemTime};

use serde::{Serialize, Serializer};

use crate::ledger::Cause;
use crate::outcome::Outcome;
use crate::schedule::Hold;

/// A check and a restore test are due this long after their last success: the part a check reads moves on this often
/// (`verify::check_part`).
pub const MAINTENANCE_EVERY: Duration = Duration::from_secs(30 * 86_400);

/// The daemon's prune after a scheduled backup is due this long after the last one that succeeded (Atticus: at most every
/// 24 hours), where the backups come every 45 minutes.
pub const PRUNE_EVERY: Duration = Duration::from_secs(86_400);

/// The jobs that keep a repository in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Maintenance {
    Prune,
    Check,
    /// The restore test.
    Verify,
}

impl Maintenance {
    pub const ALL: [Maintenance; 3] = [Maintenance::Prune, Maintenance::Check, Maintenance::Verify];

    pub fn name(self) -> &'static str {
        match self {
            Maintenance::Prune => "prune",
            Maintenance::Check => "check",
            Maintenance::Verify => "verify",
        }
    }

    pub fn from_name(name: &str) -> Option<Maintenance> {
        Maintenance::ALL.into_iter().find(|task| task.name() == name)
    }

    /// How long after a success the daemon's own job of this kind is due again.
    pub fn every(self) -> Duration {
        match self {
            Maintenance::Prune => PRUNE_EVERY,
            Maintenance::Check | Maintenance::Verify => MAINTENANCE_EVERY,
        }
    }
}

/// How such a job ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum MaintenanceResult {
    Ok,
    Failed,
    /// It did not run, or it ran and could prove nothing. Never a pass.
    Skipped,
}

impl MaintenanceResult {
    pub const ALL: [MaintenanceResult; 3] =
        [MaintenanceResult::Ok, MaintenanceResult::Failed, MaintenanceResult::Skipped];

    pub fn name(self) -> &'static str {
        match self {
            MaintenanceResult::Ok => "ok",
            MaintenanceResult::Failed => "failed",
            MaintenanceResult::Skipped => "skipped",
        }
    }

    pub fn from_name(name: &str) -> Option<MaintenanceResult> {
        MaintenanceResult::ALL.into_iter().find(|result| result.name() == name)
    }
}

/// Why such a job did not end `ok`: a word of this list, of a hold of the schedule, of a ledger cause or of an
/// outcome.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaintenanceCause(&'static str);

impl MaintenanceCause {
    /// The job began and never ended.
    pub const INTERRUPTED: MaintenanceCause = MaintenanceCause("interrupted");
    /// The automatic prune does not run while the target's last check is failed.
    pub const CHECK_FAILED: MaintenanceCause = MaintenanceCause("check-failed");
    /// The check found the repository damaged.
    pub const NOT_SOUND: MaintenanceCause = MaintenanceCause("not-sound");
    /// The target holds no snapshot of the source.
    pub const NO_SNAPSHOT: MaintenanceCause = MaintenanceCause("no-snapshot");
    /// What the repository gave back is not what the source holds.
    pub const MISMATCH: MaintenanceCause = MaintenanceCause("mismatch");
    /// The snapshot, or a file of it, could not be read back.
    pub const UNREADABLE: MaintenanceCause = MaintenanceCause("unreadable");
    /// The snapshot holds no file of a size to compare.
    pub const NOTHING_TO_COMPARE: MaintenanceCause = MaintenanceCause("nothing-to-compare");
    /// Every file tried had changed since the snapshot.
    pub const SOURCE_CHANGED: MaintenanceCause = MaintenanceCause("source-changed");
    /// A dump source that declares no test of its own.
    pub const NO_TEST: MaintenanceCause = MaintenanceCause("no-test");

    const OWN: [MaintenanceCause; 9] = [
        MaintenanceCause::INTERRUPTED,
        MaintenanceCause::CHECK_FAILED,
        MaintenanceCause::NOT_SOUND,
        MaintenanceCause::NO_SNAPSHOT,
        MaintenanceCause::MISMATCH,
        MaintenanceCause::UNREADABLE,
        MaintenanceCause::NOTHING_TO_COMPARE,
        MaintenanceCause::SOURCE_CHANGED,
        MaintenanceCause::NO_TEST,
    ];

    pub fn hold(hold: Hold) -> MaintenanceCause {
        MaintenanceCause(hold.name())
    }

    /// The cause of an operation that failed: the ledger cause where there is one, else the outcome's name.
    pub fn failure(outcome: Outcome, cause: Option<Cause>) -> MaintenanceCause {
        MaintenanceCause(cause.map_or_else(|| outcome.name(), Cause::name))
    }

    pub fn name(self) -> &'static str {
        self.0
    }

    pub fn from_name(name: &str) -> Option<MaintenanceCause> {
        MaintenanceCause::OWN
            .into_iter()
            .map(MaintenanceCause::name)
            .chain(Hold::ALL.map(Hold::name))
            .chain(Cause::ALL.map(Cause::name))
            .chain(Outcome::ALL.map(Outcome::name))
            .find(|known| *known == name)
            .map(MaintenanceCause)
    }
}

impl Serialize for MaintenanceCause {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.0)
    }
}

/// What the ledger knows of one such job of one target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MaintenanceEntry {
    pub last_run: SystemTime,
    pub last_success: Option<SystemTime>,
    pub result: MaintenanceResult,
    pub cause: Option<MaintenanceCause>,
}

/// Whether the daemon's own job of kind `task` with `entry` on record is due at `now`: none on record, the last one did
/// not end `ok` (it failed or was skipped), or its success is [`Maintenance::every`] old, or dated after now (a clock
/// that was set back). A person's job counts as any: it is in the ledger as the daemon's is.
pub fn due(task: Maintenance, entry: Option<&MaintenanceEntry>, now: SystemTime) -> bool {
    let Some(entry) = entry.filter(|e| e.result == MaintenanceResult::Ok) else { return true };
    entry.last_success.and_then(|at| now.duration_since(at).ok()).is_none_or(|age| age >= task.every())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ledger::Ledger;
    use crate::textfile::{parse, render};

    fn t(days: u32) -> SystemTime {
        SystemTime::UNIX_EPOCH + days * Duration::from_secs(86_400)
    }

    #[test]
    fn a_maintenance_cause_is_a_word_from_a_fixed_list() {
        let known = [
            "interrupted",
            "check-failed",
            "not-sound",
            "no-snapshot",
            "mismatch",
            "on-battery",
            "no-backup",
            "wrong-password",
        ];
        for word in known {
            assert_eq!(MaintenanceCause::from_name(word).map(MaintenanceCause::name), Some(word));
        }
        for text in ["", "the file a.txt is not what the snapshot holds", "/home/a", "Mismatch"] {
            assert_eq!(MaintenanceCause::from_name(text), None, "{text}");
        }
        // and the ledger file holds no other: a line with other text is refused whole
        let line = |cause: &str| {
            format!(
                "p_backup_maintenance_last_run_timestamp_seconds{{target=\"t\",job=\"check\"}} 5\n\
                     p_backup_maintenance_last_result{{target=\"t\",job=\"check\",result=\"failed\",cause=\"{cause}\"}} 1\n"
            )
        };
        assert!(parse(&line("not-sound"), "p_").is_ok());
        assert_eq!(parse(&line("/home/a/secret"), "p_").map_err(|e| e.0), Err(2));
    }

    #[test]
    fn a_skipped_job_lifts_no_failure_and_only_an_ok_of_the_same_job_does() {
        use MaintenanceResult::{Failed, Ok, Skipped};
        let mut ledger = Ledger::default();
        let mut run = |task, result, cause, day| {
            let changed = ledger.maintained("t", task, result, cause, t(day));
            (changed, *ledger.maintenance("t", task).unwrap(), ledger.clone())
        };
        run(Maintenance::Check, Ok, None, 1);
        run(Maintenance::Check, Failed, Some(MaintenanceCause::NOT_SOUND), 2);
        let (changed, entry, _) = run(Maintenance::Check, Skipped, Some(MaintenanceCause::hold(Hold::OnBattery)), 3);
        assert!(!changed);
        assert_eq!((entry.result, entry.last_run, entry.last_success), (Failed, t(2), Some(t(1))));
        let (_, entry, _) = run(Maintenance::Prune, Ok, None, 4);
        assert_eq!(entry.result, Ok);
        let (_, entry, ledger) = run(Maintenance::Check, Ok, None, 5);
        assert_eq!((entry.result, entry.cause, entry.last_success), (Ok, None, Some(t(5))));
        assert_eq!(parse(&render(&ledger, "p_"), "p_").as_ref(), std::result::Result::Ok(&ledger));
    }

    #[test]
    fn a_check_and_a_restore_test_are_due_a_month_after_a_success_a_prune_a_day_after_and_at_once_after_anything_else()
    {
        let ok = MaintenanceEntry {
            last_run: t(100),
            last_success: Some(t(100)),
            result: MaintenanceResult::Ok,
            cause: None,
        };
        assert!(due(Maintenance::Check, None, t(100)));
        assert!(!due(Maintenance::Check, Some(&ok), t(129)));
        assert!(due(Maintenance::Check, Some(&ok), t(130)));
        assert!(due(Maintenance::Check, Some(&ok), t(99)), "a clock set back");
        // a prune is due a day after its success, not a month
        let hours = |h: u64| t(100) + Duration::from_secs(h * 3600);
        assert!(!due(Maintenance::Prune, Some(&ok), hours(23)));
        assert!(due(Maintenance::Prune, Some(&ok), hours(24)));
        assert!(due(Maintenance::Prune, None, t(100)));
        for task in [Maintenance::Check, Maintenance::Prune] {
            for result in [MaintenanceResult::Failed, MaintenanceResult::Skipped] {
                assert!(due(task, Some(&MaintenanceEntry { result, ..ok }), hours(1)), "{task:?} {result:?}");
            }
        }
    }
}
