//! The service: the catalogues that are on, offered through the shared layer. It performs only for the one configured
//! person, and only through sudo to the runner, as the catalogue's account.

use std::path::PathBuf;
use std::process::Command;
use std::time::Duration;

use p_act::rating::Rating;
use p_act::service::outcome::{Outcome, Why};
use p_act::service::{Actions, Approved, Caller, Rejected, ToolSpec};

use crate::{Catalogue, SERVICE_NAME, exec, runner, sized, verb};

/// The shared core with porter's actions.
pub type Service = p_act::service::Service<PorterActions>;

/// How long a run of the runner may take: longer than its three runs of a command at their limit.
pub const RUN_LIMIT: Duration = Duration::from_secs(180);
/// More than a runner's answer can be (it caps it at 1 MiB).
const OUTPUT_CAP: usize = 3 << 20;

const INSTRUCTIONS: &str = "The tools read and write the mail of one city's mailbox human, for one person. A call may need your person's approval and then waits for it until its deadline. \
The first text content of a result is an outcome: declined and refused are decisions, do not repeat the call unchanged; refused with try-later may be asked again later; expired and unavailable mean nothing happened; failed means a command was started and may have had its effect.";

/// How the service reaches a catalogue's account: `sudo -n -u <account> -- <runner> run <catalogue> <verb> [param...]`,
/// which is what the account's one sudo rule allows.
#[derive(Debug, Clone)]
pub struct Sudo {
    pub sudo: PathBuf,
    pub runner: PathBuf,
    pub limit: Duration,
}

impl Sudo {
    fn run(&self, account: &str, catalogue: &str, verb: &str, params: &[String]) -> (Outcome, String) {
        let mut sudo = Command::new(&self.sudo);
        sudo.args(["-n", "-u", account, "--"])
            .arg(&self.runner)
            .args(["run", catalogue, verb])
            .args(params)
            .env_clear();
        match exec::bounded(&mut sudo, self.limit, OUTPUT_CAP) {
            Err(e) => (Outcome::Unavailable, format!("sudo:not started: {e}")),
            Ok(out) => outcome(&out),
        }
    }
}

/// What an agent is told of how the runner ended, and the exact cause for the log. `unavailable` only where certainly
/// nothing was changed.
#[must_use]
pub fn outcome(out: &exec::Output) -> (Outcome, String) {
    let said = |outcome: Outcome, what: &str| (outcome, format!("{what}: {}", out.said()));
    if out.timed_out {
        return said(Outcome::Failed, "run-limit");
    }
    match out.code {
        Some(code) if code == i32::from(runner::RC_DONE) => match String::from_utf8(out.stdout.clone()) {
            Ok(answer) if !out.over => (Outcome::Done { rc: 0, answer }, "ran".into()),
            _ => said(Outcome::Failed, "runner-answer"),
        },
        Some(code) if code == i32::from(runner::RC_UNAVAILABLE) => said(Outcome::Unavailable, "runner-unavailable"),
        Some(code) if code == i32::from(runner::RC_REFUSED) => {
            said(Outcome::Refused(Why::NotAllowed), "runner-refused")
        }
        Some(code) if code == i32::from(runner::RC_FAILED) => said(Outcome::Failed, "runner-failed"),
        // sudo's own code when it will not run the program (no rule, a password): the runner never gives 1.
        Some(1) => said(Outcome::Unavailable, "sudo-refused"),
        Some(code) => said(Outcome::Failed, &format!("runner-code:{code}")),
        None => said(Outcome::Failed, &format!("runner-signal:{}", out.signal.unwrap_or(0))),
    }
}

/// The service's actions: the tools of the catalogues that are on.
pub struct PorterActions {
    person: String,
    sudo: Sudo,
    catalogues: Vec<Box<dyn Catalogue>>,
    tools: Vec<ToolSpec>,
}

impl PorterActions {
    #[must_use]
    pub fn new(person: String, sudo: Sudo, catalogues: Vec<Box<dyn Catalogue>>) -> Self {
        let tools = catalogues.iter().flat_map(|c| c.tools()).collect();
        Self { person, sudo, catalogues, tools }
    }

    fn of(&self, action: &str) -> Option<(&dyn Catalogue, String)> {
        self.catalogues.iter().find_map(|c| verb(c.name(), action).map(|v| (&**c, v)))
    }

    fn tool(&self, action: &str) -> Option<&ToolSpec> {
        self.tools.iter().find(|t| t.action == action)
    }
}

impl Actions for PorterActions {
    fn name(&self) -> &str {
        SERVICE_NAME
    }

    fn catalogue(&self) -> &[ToolSpec] {
        &self.tools
    }

    fn instructions(&self) -> &str {
        INSTRUCTIONS
    }

    /// The patterns are the core's check; the number and the lengths are here.
    fn arguments_ok(&self, action: &str, params: &[String]) -> bool {
        self.tool(action).is_some_and(|tool| sized(tool, params))
    }

    fn rate(&self, _caller: &Caller, action: &str, params: &[String]) -> Result<Rating, Rejected> {
        self.of(action)
            .and_then(|(catalogue, _)| catalogue.rate(action, params))
            .ok_or_else(|| Rejected::Invalid("unknown action".into()))
    }

    fn perform(
        &self,
        caller: &Caller,
        _approved: Approved,
        _call_id: &str,
        _until: i64,
        action: &str,
        params: &[String],
    ) -> (Outcome, String) {
        // Here the person is verified: the approval is over this call, by the person's own keys.
        if caller.person() != self.person {
            return (Outcome::Refused(Why::NotAllowed), "service-rule:not the configured person".into());
        }
        let Some((catalogue, verb)) = self.of(action) else {
            return (Outcome::Unavailable, "catalogue:none".into());
        };
        self.sudo.run(catalogue.account(), catalogue.name(), &verb, params)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_agent_hears_unavailable_only_where_nothing_was_changed() {
        let ran = |code, signal, timed_out| exec::Output {
            code,
            signal,
            timed_out,
            stdout: Vec::new(),
            over: false,
            stderr: Vec::new(),
        };
        for (code, signal, timed_out, agent) in [
            (Some(0), None, false, "done"),
            (Some(3), None, false, "unavailable"),
            (Some(64), None, false, "refused"),
            (Some(70), None, false, "failed"),
            (Some(1), None, false, "unavailable"),
            (Some(101), None, false, "failed"),
            (None, Some(9), false, "failed"),
            (None, Some(9), true, "failed"),
        ] {
            assert_eq!(outcome(&ran(code, signal, timed_out)).0.word(), agent, "{code:?} {signal:?} {timed_out}");
        }
    }
}
