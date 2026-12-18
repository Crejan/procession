//! `prune`, `check` and `verify` as jobs of the daemon: asked for over the socket, and after a scheduled backup that
//! stored a snapshot.
//!
//! **What follows a scheduled backup**, for its target and one after the other, each a job of its own: the check where
//! it is due, the retention (`prune`) where the target has one and none was done in the last 24 hours, the restore test where it is due
//! (`p_reserve_core::maintenance::due`). The next job is put on the list as the one before ends, under one lock, so
//! that the target's repository is not free between them. A cancel of one of them, or of the backup, ends the sequence. A
//! requested backup is followed by nothing.
//!
//! **Before each of them** the schedule's network, power and target gates are asked again, not the quiet moment; one
//! that holds makes the job `skipped` with its name as the cause. **A target whose last check is failed is not pruned**
//! by the daemon (an interrupted check is a failed one): the prune is `skipped` with `check-failed`. A person's prune
//! is held by neither.
//!
//! **Words only.** The job, the ledger, `health` and the log get the result, counts and a cause of a fixed list: the
//! engine's findings and the restore test's words can name a file of a snapshot, and a scheduled check or restore test
//! asks nobody's yes.

use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

use p_reserve_core::health::TargetHealth;
use p_reserve_core::maintenance::{Maintenance, MaintenanceCause, MaintenanceResult, due};
use p_reserve_core::marker::{Job, JobKind, Marker};
use p_reserve_core::verify::check_part;
use p_reserve_core::{Ledger, Outcome, Pair};

use super::browse::Refusal;
use super::{Daemon, Finish, Plan, Report, log, unix};
use crate::config::Keeping;
use crate::maintain::{Judged, Tested, failed, judged_check, judged_tests, pairs_of, rotated, seed, verify_pair};
use crate::repo::Failure;
use crate::serve::proto::{Code, Topic};

/// The order of what follows a scheduled backup: the check first, so that damage just found is not pruned over.
const SEQUENCE: [Maintenance; 3] = [Maintenance::Check, Maintenance::Prune, Maintenance::Verify];

/// The job that is to be run next, as it was put on the list.
pub(super) type Next = Option<(String, Plan)>;

impl Daemon {
    /// A person's request, once the yes stands where one is needed: accept the job, which answers the request. `Err`
    /// where no job was accepted and nothing has been answered.
    pub(super) fn request_maintenance(
        self: &Arc<Self>,
        conn: u64,
        id: &str,
        task: Maintenance,
        target: &str,
    ) -> Result<(), Refusal> {
        let config = self.config();
        let Some(declared) = config.target(target) else { return Err((Code::NotFound, None)) };
        if task == Maintenance::Prune && declared.retention.is_none() {
            return Err((Code::Refused, Some("no-retention")));
        }
        if task == Maintenance::Verify && pairs_of(&self.config(), target).is_empty() {
            return Err((Code::Refused, Some("no-pair")));
        }
        let plan = Plan::Maintain { task, target: target.to_owned(), scheduled: false };
        self.start_reply(conn, id, Some(plan));
        Ok(())
    }

    /// The job that follows `done` in what comes after a scheduled backup to `target` (`None`: the backup itself).
    pub(super) fn following(&self, target: &str, done: Option<Maintenance>) -> Option<Plan> {
        let ledger = self.settled()?;
        let after = done.map_or(0, |done| SEQUENCE.iter().position(|t| *t == done).map_or(SEQUENCE.len(), |i| i + 1));
        let now = SystemTime::now();
        let task = SEQUENCE[after..].iter().copied().find(|task| match task {
            Maintenance::Check => due(*task, ledger.maintenance(target, *task), now),
            // at most every 24 hours, where the target has a retention (a Mac always has one)
            Maintenance::Prune => {
                self.config().target(target).is_some_and(|t| t.retention.is_some())
                    && due(*task, ledger.maintenance(target, *task), now)
            }
            Maintenance::Verify => {
                !pairs_of(&self.config(), target).is_empty() && due(*task, ledger.maintenance(target, *task), now)
            }
        })?;
        Some(Plan::Maintain { task, target: target.to_owned(), scheduled: true })
    }

    /// The ledger, with the jobs that began and never ended recorded first: a check that a command beside the daemon
    /// did not finish holds the prune like any failed one. `None`, with the cause logged, where it cannot be had.
    fn settled(&self) -> Option<Ledger> {
        match self.books.recover().and_then(|found| Ok((found, self.books.load()?))) {
            Ok((found, ledger)) => {
                for job in &found {
                    for pair in &job.pairs {
                        self.health_event(&ledger, pair);
                    }
                    for target in &job.targets {
                        self.target_event(&ledger, target);
                    }
                }
                Some(ledger)
            }
            Err(e) => {
                log(&format!("the ledger cannot be read: {}", p_reserve_core::text::for_log(&e.to_string())));
                None
            }
        }
    }

    /// Where the site's retention binds over a `[site.retention]` of the file, the log says so: once, and again each
    /// time what binds changes. What binds is read anew at each prune and kept nowhere but here, for this.
    fn say_what_keeps(&self, keeping: Keeping) {
        let mut told = self.retention_told.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let binds = keeping.by_site.then_some(keeping.retention);
        if *told != binds && self.config().own_site_retention && binds.is_some() {
            log("the site's retention binds: `[site.retention]` of the settings file is not used");
        }
        *told = binds;
    }

    fn target_event(&self, ledger: &Ledger, target: &str) {
        if self.config().target(target).is_none() {
            return;
        }
        if let Ok(value) = serde_json::to_value(TargetHealth::of(ledger, target)) {
            self.lock().emit(Topic::Health, "target", None, &value);
        }
    }

    /// Why a job that the daemon would run by itself does not run now. `Err` where that cannot be told.
    fn held_back(&self, task: Maintenance, target: &str) -> Result<Option<MaintenanceCause>, ()> {
        if task == Maintenance::Prune {
            let ledger = self.settled().ok_or(())?;
            let check = ledger.maintenance(target, Maintenance::Check);
            if check.is_some_and(|check| check.result == MaintenanceResult::Failed) {
                return Ok(Some(MaintenanceCause::CHECK_FAILED));
            }
        }
        let schedule = self.schedule.as_ref().ok_or(())?;
        // `forced`: the job follows a backup that waited for a quiet moment
        let holds = schedule.policy().holds(true, schedule.platform.as_ref(), || self.config().reachable(target));
        Ok(holds.first().copied().map(MaintenanceCause::hold))
    }

    /// The thread of a maintenance job.
    pub(super) fn maintain(&self, id: &str, task: Maintenance, target: &str, scheduled: bool) -> Next {
        self.set_running(id);
        let held = if scheduled {
            let Ok(held) = self.held_back(task, target) else {
                self.finish(id, Finish::failed());
                return None;
            };
            held
        } else {
            None
        };
        // A prune and a check write to the repository: their marker says so while they run.
        let kind = match task {
            Maintenance::Prune => Some(JobKind::Prune),
            Maintenance::Check => Some(JobKind::Check),
            Maintenance::Verify => None,
        };
        let marker = match kind.filter(|_| held.is_none()) {
            None => None,
            Some(kind) => match self.begin(id, kind, pairs_of(&self.config(), target), Some(target)) {
                Some(marker) => Some(marker),
                None => {
                    self.finish(id, Finish::failed());
                    return None;
                }
            },
        };
        if !self.enter_engine(id) {
            // Cancelled before anything was done: nothing is recorded, and nothing follows.
            self.end(marker);
            self.finish(id, Finish::Cancelled);
            return None;
        }
        let (judged, report) = match held {
            Some(cause) => {
                let tested = (task == Maintenance::Verify).then_some(Report::Tested(MaintenanceResult::Skipped));
                ((MaintenanceResult::Skipped, Some(cause)), tested)
            }
            None => self.run_maintenance(task, target),
        };
        let recorded = self.record_maintenance(target, task, judged);
        let Some(ledger) = recorded else {
            // The marker stays: the result is not in the ledger, so the next look says so. Nothing follows.
            drop(marker);
            self.finish(id, Finish::failed());
            return None;
        };
        self.end(marker);
        log(&words(task, target, judged, report));
        self.target_event(&ledger, target);
        let next = if scheduled { self.following(target, Some(task)) } else { None };
        let (result, cause) = judged;
        let outcome = match result {
            MaintenanceResult::Ok => Outcome::Ok.name(),
            MaintenanceResult::Skipped => Outcome::NotRun.name(),
            // the outcome by name where that is the cause
            MaintenanceResult::Failed => {
                cause.and_then(|c| Outcome::from_name(c.name())).unwrap_or(Outcome::Failed).name()
            }
        };
        self.finish_then(id, Finish::Maintained { outcome, cause: cause.map(MaintenanceCause::name), report }, next)
    }

    /// Record a job's result. `None`, with the cause logged, where the ledger cannot be written.
    pub(super) fn record_maintenance(
        &self,
        target: &str,
        task: Maintenance,
        (result, cause): Judged,
    ) -> Option<Ledger> {
        self.books
            .maintained(target, task, result, cause, SystemTime::now())
            .map_err(|e| {
                log(&format!("the ledger cannot be written: {}", p_reserve_core::text::for_log(&e.to_string())))
            })
            .ok()
    }

    /// The marker of a job that is starting.
    pub(super) fn begin(&self, id: &str, kind: JobKind, pairs: Vec<Pair>, target: Option<&str>) -> Option<Marker> {
        let job = Job { id: id.to_owned(), kind, pairs, target: target.map(str::to_owned), started: SystemTime::now() };
        self.books
            .begin(&job)
            .map_err(|e| log(&format!("a job could not begin: {}", p_reserve_core::text::for_log(&e.to_string()))))
            .ok()
    }

    pub(super) fn end(&self, marker: Option<Marker>) {
        if let Some(Err(e)) = marker.map(Marker::end) {
            log(&format!("a marker could not be removed: {}", p_reserve_core::text::for_log(&e.to_string())));
        }
    }

    /// Do the work itself. Nothing the engine says leaves this function but counts and a cause.
    fn run_maintenance(&self, task: Maintenance, target: &str) -> (Judged, Option<Report>) {
        let open = || self.runner.open(&self.config(), target);
        let config = self.config();
        let declared = config.target(target);
        match task {
            Maintenance::Prune => {
                let result = declared
                    .ok_or_else(|| crate::repo::plain("no retention"))
                    .and_then(|t| self.runner.retention(&self.config(), t))
                    .and_then(|k| k.ok_or_else(|| crate::repo::plain("no retention")))
                    .and_then(|keeping| {
                        self.say_what_keeps(keeping);
                        open()?
                            .prune(
                                &keeping.retention.policy(),
                                &declared.map(crate::config::prune_limits).unwrap_or_default(),
                                false,
                            )
                            .map_err(Failure::from)
                    });
                match result {
                    Ok(summary) => {
                        let report = Report::Pruned { forgotten: summary.forgotten.len() as u64, kept: summary.kept };
                        ((MaintenanceResult::Ok, None), Some(report))
                    }
                    Err(failure) => (failed(&failure), None),
                }
            }
            Maintenance::Check => {
                let groups = declared.and_then(|t| t.check).and_then(|c| c.read_groups).unwrap_or(0);
                let part = check_part(groups, unix(SystemTime::now()));
                let result = open().and_then(|engine| engine.check(part).map_err(Failure::from));
                let report = result
                    .as_ref()
                    .ok()
                    .map(|s| Report::Checked { errors: s.errors.len() as u64, warnings: s.warnings.len() as u64 });
                (judged_check(&result), report)
            }
            Maintenance::Verify => {
                let mut left = Vec::new();
                let seed = seed();
                let zfs = p_reserve_core::zfs::System::default();
                let now = SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
                let tests: Vec<Tested> = rotated(&self.config(), pairs_of(&self.config(), target), now)
                    .iter()
                    .map(|pair| verify_pair(&self.config(), pair, seed, &zfs, &open, &mut left))
                    .collect();
                if !left.is_empty() {
                    log(&format!("verify {target}: a copy of a dump could not be removed from its scratch directory"));
                }
                let judged = judged_tests(&tests);
                (judged, Some(Report::Tested(judged.0)))
            }
        }
    }
}

/// A job's line in the daemon's log.
fn words(task: Maintenance, target: &str, (result, cause): Judged, report: Option<Report>) -> String {
    let cause = cause.map_or_else(String::new, |cause| format!(" ({})", cause.name()));
    let counts = match report {
        Some(Report::Pruned { forgotten, kept }) => format!(", {forgotten} forgotten, {kept} kept"),
        Some(Report::Checked { errors, warnings }) => format!(", {errors} errors, {warnings} warnings"),
        Some(Report::Tested(_)) | None => String::new(),
    };
    format!("{} {target}: {}{cause}{counts}", task.name(), result.name())
}
