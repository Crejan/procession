//! Long work on `control.sock` has an identifier, progress as events and a cancel (ADR
//! `mac-apps-from-atticus-behind-the-sockets`, point 6). Today that is `setup`.
//!
//! A job is asked for as bound to the connection (the reply comes when it ends, and closing the connection cancels
//! it, as it always did) or not (the reply is the identifier at once; the job goes on whoever is connected, and
//! the front end reads how it ended with `jobs.list` or from the event). The table holds the last [`KEPT`] jobs that
//! ended, so that no event is the only carrier of how one ended.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde_json::{Value, json};

use crate::control::Code;
use crate::events;
use crate::shared::Shared;

/// How many jobs that ended the table keeps.
pub const KEPT: usize = 16;

/// How a job stands.
#[derive(Debug, Clone, PartialEq, Eq)]
enum State {
    Running,
    Done(Value),
    Failed(Code),
    Cancelled,
}

/// One job.
pub struct Job {
    id: String,
    kind: &'static str,
    cancelled: AtomicBool,
    inner: Mutex<(State, String)>,
}

impl Job {
    /// The identifier.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    /// Whether the job was cancelled.
    #[must_use]
    pub fn cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }

    fn view(&self) -> Value {
        let (state, step) = self.inner.lock().map_or((State::Running, String::new()), |inner| inner.clone());
        let mut view = json!({
            "job": self.id,
            "kind": self.kind,
            "state": match state {
                State::Running => "running",
                State::Done(_) => "done",
                State::Failed(_) => "failed",
                State::Cancelled => "cancelled",
            },
            "step": step,
        });
        match state {
            State::Done(data) => view["data"] = data,
            State::Failed(code) => view["error"] = code.as_str().into(),
            State::Running | State::Cancelled => {}
        }
        view
    }

    /// Says where the job is, to everybody who is subscribed.
    pub fn step(&self, shared: &Shared, step: &str) {
        if let Ok(mut inner) = self.inner.lock() {
            inner.1 = step.to_owned();
        }
        shared.bus.publish(&events::of_state("job", self.view()));
    }
}

/// The jobs of one `pledge serve`.
#[derive(Default)]
pub struct Jobs {
    table: Mutex<Table>,
}

#[derive(Default)]
struct Table {
    next: u64,
    running: Vec<Arc<Job>>,
    ended: VecDeque<Arc<Job>>,
}

impl Jobs {
    /// Starts a job of `kind`; the caller runs it and then calls [`Jobs::finish`].
    ///
    /// # Panics
    ///
    /// If the table was poisoned.
    pub fn start(&self, shared: &Shared, kind: &'static str) -> Arc<Job> {
        let job = {
            let mut table = self.table.lock().expect("jobs");
            table.next += 1;
            let job = Arc::new(Job {
                id: format!("j{}", table.next),
                kind,
                cancelled: AtomicBool::new(false),
                inner: Mutex::new((State::Running, "starting".to_owned())),
            });
            table.running.push(Arc::clone(&job));
            job
        };
        shared.bus.publish(&events::of_state("job", job.view()));
        job
    }

    /// Ends `job` with `result`: a job that was cancelled ends as cancelled, whatever came of it.
    ///
    /// # Panics
    ///
    /// If the table was poisoned.
    pub fn finish(&self, shared: &Shared, job: &Arc<Job>, result: &Result<Value, Code>) {
        {
            let mut table = self.table.lock().expect("jobs");
            let state = match result {
                _ if job.cancelled() => State::Cancelled,
                Ok(data) => State::Done(data.clone()),
                Err(code) => State::Failed(*code),
            };
            if let Ok(mut inner) = job.inner.lock() {
                inner.0 = state;
            }
            table.running.retain(|running| !Arc::ptr_eq(running, job));
            table.ended.push_back(Arc::clone(job));
            while table.ended.len() > KEPT {
                table.ended.pop_front();
            }
        }
        shared.bus.publish(&events::of_state("job", job.view()));
    }

    /// The running jobs and those that ended, oldest first.
    ///
    /// # Panics
    ///
    /// If the table was poisoned.
    #[must_use]
    pub fn list(&self) -> Value {
        let table = self.table.lock().expect("jobs");
        json!({"jobs": table.ended.iter().chain(table.running.iter()).map(|job| job.view()).collect::<Vec<_>>()})
    }

    /// Cancels the running job `id`. The job ends when its work sees it; this does not wait for that.
    ///
    /// # Errors
    ///
    /// [`Code::NotFound`] for an identifier that is none or of a job that ended.
    ///
    /// # Panics
    ///
    /// If the table was poisoned.
    pub fn cancel(&self, id: &str) -> Result<Value, Code> {
        let table = self.table.lock().expect("jobs");
        let job = table.running.iter().find(|job| job.id == id).ok_or(Code::NotFound)?;
        job.cancelled.store(true, Ordering::SeqCst);
        Ok(json!({}))
    }
}
