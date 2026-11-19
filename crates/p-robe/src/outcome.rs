//! What an agent is told: the classes and the mapping of pledge's and the broker's exact codes are `p_act::service::outcome`'s,
//! the same for every service. What the dispatcher's exit codes mean is probe's, and is here.

pub use p_act::service::outcome::*;

/// What an agent is told of how the dispatcher ended, and the exact cause for the log.
///
/// `unavailable` only where the verb certainly did not start (sudo refused, the dispatcher refused, was
/// busy or found the deadline past, or said it could not write its audit line); `failed` wherever it
/// may have: the dispatcher's 70, a signal, the run limit, a code nobody defined.
#[must_use]
pub fn dispatcher(run: &crate::runner::RunOutput) -> (Outcome, String) {
    use crate::dispatch::{RC_BUSY, RC_EXPIRED, RC_FAILED, RC_REFUSED, RC_UNAVAILABLE};
    let said = |outcome: Outcome, exact: &str| (outcome, exact.to_string());
    if run.timed_out {
        return said(Outcome::Failed, "run-limit");
    }
    if let Some(signal) = run.signal {
        return (Outcome::Failed, format!("dispatcher-signal:{signal}"));
    }
    match run.rc {
        0 => said(Outcome::Done { rc: 0, answer: run.stdout.clone() }, "ran"),
        RC_REFUSED => said(Outcome::Refused(Why::NotAllowed), "dispatcher-refused"),
        RC_UNAVAILABLE => said(Outcome::Unavailable, "dispatcher-unavailable"),
        RC_BUSY => said(Outcome::Refused(Why::TryLater), "dispatcher-busy"),
        // Could not start before the deadline: nothing ran, and the call is over: expired, not try-later.
        RC_EXPIRED => said(Outcome::Expired, "dispatcher-deadline"),
        RC_FAILED => said(Outcome::Failed, "dispatcher-failed"),
        // sudo's own exit code when it will not run the program (no rule, no password): the dispatcher
        // never gives 1.
        1 => said(Outcome::Unavailable, "sudo-refused"),
        rc => (Outcome::Failed, format!("dispatcher-code:{rc}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn word(outcome: &Outcome) -> String {
        match outcome.reason() {
            Some(reason) => format!("{}/{reason}", outcome.word()),
            None => outcome.word().to_string(),
        }
    }

    fn ran(rc: u8) -> crate::runner::RunOutput {
        crate::runner::RunOutput { rc, timed_out: false, signal: None, stdout: "{\"type\":\"header\"}\n".into() }
    }

    #[test]
    fn what_the_dispatcher_did_is_unavailable_only_where_nothing_was_started() {
        for (rc, agent, exact) in [
            (0, "done", "ran"),
            (3, "unavailable", "dispatcher-unavailable"),
            (64, "refused/not-allowed", "dispatcher-refused"),
            (70, "failed", "dispatcher-failed"),
            (75, "refused/try-later", "dispatcher-busy"),
            (76, "expired", "dispatcher-deadline"),
            (1, "unavailable", "sudo-refused"),
            (2, "failed", "dispatcher-code:2"),
            (101, "failed", "dispatcher-code:101"),
            (255, "failed", "dispatcher-code:255"),
        ] {
            let (outcome, said) = dispatcher(&ran(rc));
            assert_eq!((word(&outcome).as_str(), said.as_str()), (agent, exact), "rc {rc}");
        }
        let killed = crate::runner::RunOutput { rc: 255, signal: Some(9), ..ran(255) };
        assert_eq!(dispatcher(&killed), (Outcome::Failed, "dispatcher-signal:9".to_string()));
        let slow = crate::runner::RunOutput { timed_out: true, signal: Some(9), ..ran(255) };
        assert_eq!(dispatcher(&slow), (Outcome::Failed, "run-limit".to_string()));
    }
}
