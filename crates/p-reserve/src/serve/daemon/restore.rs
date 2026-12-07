//! `restore` as a job of the daemon: a part of a snapshot written to a destination on this machine.
//!
//! **After the yes.** The request waits on its connection's reading thread behind the question (`question`) like every
//! request that reads contents, and only then is the destination looked at: before it, the daemon would tell a peer what
//! is where the peer may not look. The job is accepted after that, under the yes, and goes on whatever happens to the
//! connection.
//!
//! **Never over existing files.** The destination is absolute and absent or an empty directory, checked when the request
//! is accepted and again by the engine when the job's turn comes (`p_reserve_core::engine::check_destination`, the one
//! check of the command line too). One restore writes at a time, so that two jobs that name one place cannot both find
//! it empty: the second looks only when the first has ended. Another program that writes there while a restore runs is
//! not held off, as with the command line.
//!
//! **One open repository.** A restore reads from the repository the daemon holds open for its readers and counts as one
//! of them while it runs.
//!
//! **Cancel.** Honoured while the job waits and while the engine works out what to write; from the first byte of a file
//! on the engine has no point to stop at.

use std::sync::Arc;

use p_reserve_core::engine::{BrowseError, DestinationError, RestoreStep, RestoreSummary, check_destination};
use p_reserve_core::{Cause, Outcome};

use super::browse::{Reader, Refusal};
use super::{Daemon, Finish, JobState, Kind, Plan, log};
use crate::owner::POLL;
use crate::repo::Failure;
use crate::serve::proto::{Code, Restore};

/// The restores that run or wait at once; another is `busy`.
pub(super) const MAX_RESTORES: usize = 8;

/// Whether a queued restore may start.
enum Turn {
    Wait,
    Run,
    /// A cancel came first.
    GivenUp,
}

impl Daemon {
    /// `restore`, once the yes stands where one is needed: check the destination and accept the job, which answers the
    /// request. `Err` where no job was accepted and nothing has been answered.
    pub(super) fn accept_restore(self: &Arc<Self>, conn: u64, id: &str, asked: &Restore) -> Result<(), Refusal> {
        match check_destination(&asked.destination) {
            Ok(()) => {}
            Err(DestinationError::Exists | DestinationError::NotEmpty) => {
                return Err((Code::Refused, Some("destination-exists")));
            }
            Err(DestinationError::NotAbsolute) => return Err((Code::BadRequest, Some("bad-member"))),
            Err(e @ DestinationError::Unseen(_)) => {
                log(&format!("restore {}: {}", asked.target, p_reserve_core::text::for_log(&e.to_string())));
                return Err((Code::Failed, None));
            }
        }
        self.start_reply(conn, id, Some(Plan::Restore(asked.clone())));
        Ok(())
    }

    /// The thread of a restore job: wait for its turn, write, end. It writes no marker and no ledger entry: it writes
    /// to no repository.
    pub(super) fn restore_job(&self, id: &str, asked: &Restore) {
        loop {
            if self.stopping() {
                return;
            }
            match self.turn(id) {
                Turn::Wait => std::thread::sleep(POLL),
                Turn::Run => break,
                Turn::GivenUp => return self.finish(id, Finish::Cancelled),
            }
        }
        let finish = match self.write_restore(id, asked) {
            Ok(None) => Finish::Cancelled,
            Ok(Some(RestoreSummary { files, bytes })) => ended(Outcome::Ok, None, bytes, files),
            Err(failure) => {
                log(&format!("restore {}: {}", asked.target, failure.detail));
                ended(failure.outcome, failure.cause, 0, 0)
            }
        };
        self.finish(id, finish);
    }

    /// Restores take their turns in the order they were accepted.
    fn turn(&self, id: &str) -> Turn {
        let mut state = self.lock();
        let Some(i) = state.find(id) else { return Turn::GivenUp };
        if state.jobs[i].cancel_requested {
            return Turn::GivenUp;
        }
        if state.jobs[..i].iter().any(|job| job.kind == Kind::Restore && job.state != JobState::Finished) {
            return Turn::Wait;
        }
        state.jobs[i].state = JobState::Running;
        state.emit_job(i);
        Turn::Run
    }

    fn write_restore(&self, id: &str, asked: &Restore) -> Result<Option<RestoreSummary>, Failure> {
        let reader = Reader::Job(id.to_owned());
        let mut engine = self.held(&reader, &asked.target)?;
        // A repository held since before the snapshot was stored cannot read it. It is opened anew before anything is
        // written: after that there is no second try.
        if engine.stale() {
            self.forget(&asked.target, &engine);
            drop(engine);
            engine = self.held(&reader, &asked.target)?;
        }
        let snapshot = engine.resolve(&asked.snapshot).map_err(|e| match e {
            BrowseError::NotFound => {
                Failure { outcome: Outcome::Failed, detail: "no such snapshot".to_owned(), cause: None }
            }
            BrowseError::Failed(e) => e.into(),
        })?;
        let go_on = |step| match step {
            RestoreStep::Planning => !self.cancel_asked(id),
            RestoreStep::Writing => self.enter_engine(id),
        };
        Ok(engine.restore_while(&snapshot, &asked.path, &asked.destination, &go_on)?)
    }

    fn cancel_asked(&self, id: &str) -> bool {
        let state = self.lock();
        state.find(id).is_none_or(|i| state.jobs[i].cancel_requested)
    }
}

fn ended(outcome: Outcome, cause: Option<Cause>, bytes: u64, files: u64) -> Finish {
    Finish::Ended {
        outcome: outcome.name(),
        bytes,
        files,
        unreadable: 0,
        snapshot: None,
        repository: None,
        cause: cause.map(Cause::name),
    }
}
