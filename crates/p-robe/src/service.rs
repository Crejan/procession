//! What `probe serve` does with a call is `p_act::service`'s (the core every service shares): reading and checking the call,
//! signing the request, the exchange with pledge, verifying the approval. What is probe's is here: its name, its table of
//! verbs, the class of its arguments, how their parameters rate, and what an approved call does (the dispatcher, through
//! sudo), given to the core as [`ProbeActions`].

use std::sync::Mutex;

use p_act::rating::Rating;
use p_act::service::outcome::Outcome;
use p_act::service::{Actions, Approved, Caller, Rejected, ToolSpec};

use crate::rate::{self, Mode};
use crate::rules::{ARG_MAX, check_argument};
use crate::runner::{RunError, Runner};
use crate::table::{self, Availability, Within};

pub use p_act::service::{Clock, Event, Handled, ToolCall, Trust as Settings};

/// The service's own name in a call: the type's name in the catalogue.
pub const SERVICE_NAME: &str = "probe";

/// The service: the shared core with probe's actions.
pub type Service = p_act::service::Service<ProbeActions>;

/// Probe: the verbs of its table, rated by the rule of `rate.rs`, run by the dispatcher.
pub struct ProbeActions {
    /// How an approved call is run (through sudo, or in this process in tests).
    pub runner: Box<dyn Runner>,
    /// The dispatcher's lock is per identity, and every call of the service has the service's: runs go one at a time
    /// here instead of meeting "busy".
    run_lock: Mutex<()>,
    /// The tools, from the table: the one source of what probe offers (`Actions::catalogue`).
    tools: Vec<ToolSpec>,
}

impl ProbeActions {
    #[must_use]
    pub fn new(runner: Box<dyn Runner>) -> Self {
        Self { runner, run_lock: Mutex::new(()), tools: tool_specs() }
    }
}

/// A tool for every row of the table that is ready: what the service offers, and what its entry in the broker's list names.
#[must_use]
pub fn tool_specs() -> Vec<ToolSpec> {
    table::verbs()
        .filter(|row| matches!(row.availability, Availability::Ready(_)))
        .map(|row| ToolSpec {
            action: format!("{} {}", row.noun, row.verb),
            title: row.label(),
            description: crate::mcp::description(row),
            rating: row.rating,
            host_text: row.host_text,
            max_params: if row.args.takes_any() { 64 } else { 0 },
            param_max_len: 512,
            param_pattern: Some(crate::rules::argument_pattern().to_string()),
            positions: Vec::new(),
            min_params: 0,
        })
        .collect()
}

/// The row of the table for `noun verb`, if the call's words are exactly those two.
fn row(action: &str) -> Option<&'static table::Verb> {
    let mut words = action.split(' ');
    match (words.next(), words.next(), words.next()) {
        (Some(noun), Some(verb), None) => table::find(noun, verb),
        _ => None,
    }
}

impl Actions for ProbeActions {
    fn name(&self) -> &str {
        SERVICE_NAME
    }

    fn catalogue(&self) -> &[ToolSpec] {
        &self.tools
    }

    fn instructions(&self) -> &str {
        crate::mcp::INSTRUCTIONS
    }

    fn arguments_ok(&self, _action: &str, params: &[String]) -> bool {
        params.len() <= ARG_MAX && params.iter().all(|param| check_argument(param).is_ok())
    }

    fn rate(&self, _caller: &Caller, action: &str, params: &[String]) -> Result<Rating, Rejected> {
        let verb = row(action).ok_or_else(|| Rejected::Invalid("unknown action".to_string()))?;
        rate::rate(verb, params, Mode::Name).map(|rated| rated.rating).map_err(|e| Rejected::Invalid(e.0))
    }

    fn perform(
        &self,
        _caller: &Caller,
        approved: Approved,
        call_id: &str,
        until: i64,
        action: &str,
        params: &[String],
    ) -> (Outcome, String) {
        let _one_at_a_time = self.run_lock.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let within = Within { rating: approved.rating, host_text: approved.host_text };
        match self.runner.run(within, call_id, until, action, params) {
            Err(RunError::NotStarted(why)) => (Outcome::Unavailable, format!("run:{why}")),
            Err(RunError::Lost(why)) => (Outcome::Failed, format!("run-lost:{why}")),
            Ok(out) => crate::outcome::dispatcher(&out),
        }
    }
}
