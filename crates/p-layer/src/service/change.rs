//! The three change tools: one thread of the person's own processes, through the daemon's change socket
//! (`POST /act`, `crate::act`). Parameters by position: `tgid`, `tid`, `start_time`, `comm`, `from`, `to`.
//!
//! Ratings (the operator's answer to Q1, by case): affinity, nice, a policy to `other` and a lower realtime priority
//! of the same policy are open/recoverable/brief; into realtime, a higher realtime priority, fifo and rr swapped,
//! and parameters that do not parse are open/recoverable/outage. A same realtime policy at the same priority is
//! outage too: no case names it. Rating by the call's own `from` is sound: the daemon acts only while the live value
//! is `from`.

use std::path::Path;
use std::time::Duration;

use p_act::rating::{Damage, Disruption, Exposure, Rating};
use p_act::service::outcome::{Outcome, Why};
use p_act::service::{ParamSpec, ToolSpec};
use p_roc::{CpuSet, Policy};
use serde::Serialize;

use crate::act::{Knob, Values};
use crate::authz::{Class, NewPolicy};
use crate::client::{GetError, Reply};
use crate::view::SCHEMA_VERSION;

/// A change that slows only the person's own threads, or moves them among CPUs.
pub const BRIEF: Rating = Rating::new(Exposure::Open, Damage::Recoverable, Disruption::Brief);
/// A change that can stall other threads of a CPU: a realtime thread that spins. Needs a confirmed approval.
pub const OUTAGE: Rating = Rating::new(Exposure::Open, Damage::Recoverable, Disruption::Outage);

/// The longest `comm` a call may give, in bytes.
pub const MAX_COMM_PARAM: usize = 512;

/// What every change tool's description says after its own part.
const DESCRIPTION: &str = "Changes one thread of your person's own processes. Take tgid (pid), tid, start_time and \
                           comm from player_threads, and from as the value that view shows; to is the new value. If \
                           the live value is no longer from, nothing changes. done states the effective value, which \
                           the kernel may have narrowed.";

/// Which knob a tool sets.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Affinity,
    Nice,
    Policy,
}

struct Tool {
    action: &'static str,
    kind: Kind,
    /// The pattern of `from` and `to`, and their longest form in bytes.
    value_pattern: &'static str,
    value_max: usize,
    /// What the tool sets, and how it rates.
    summary: &'static str,
}

const TOOLS: [Tool; 3] = [
    Tool {
        action: "player set affinity",
        kind: Kind::Affinity,
        value_pattern: "^[0-9]+(-[0-9]+)?(,[0-9]+(-[0-9]+)?)*$",
        value_max: 512,
        summary: "Sets the CPU affinity; from and to are CPU lists such as 0-3,6. Every call rates brief",
    },
    Tool {
        action: "player set nice",
        kind: Kind::Nice,
        value_pattern: "^-?[0-9]{1,2}$",
        value_max: 3,
        summary: "Sets the nice value, -20 to 19. Every call rates brief",
    },
    Tool {
        action: "player set policy",
        kind: Kind::Policy,
        value_pattern: "^(other 0|(fifo|rr) [1-9][0-9]?)$",
        value_max: 7,
        summary: "Sets the policy: other 0, fifo 1-99 or rr 1-99. Into realtime, a higher realtime priority, or fifo \
                  and rr swapped rates outage; the rest brief",
    },
];

fn tool(action: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.action == action)
}

/// Whether `action` is one of the change tools.
#[must_use]
pub fn is_change(action: &str) -> bool {
    tool(action).is_some()
}

fn position(name: &str, max_len: usize, pattern: Option<&str>) -> ParamSpec {
    ParamSpec { name: name.into(), max_len, pattern: pattern.map(str::to_owned), narrowable: false }
}

/// The three tools' listings.
pub(super) fn tool_specs() -> Vec<ToolSpec> {
    TOOLS
        .iter()
        .map(|t| {
            let [exposure, damage, disruption] = super::word(OUTAGE);
            let id = "^[1-9][0-9]{0,9}$";
            ToolSpec {
                action: t.action.into(),
                title: t.action.into(),
                description: format!(
                    "Rated (worst case): exposure {exposure}, damage {damage}, disruption {disruption}. {}. \
                     {DESCRIPTION} Your person may be asked; the call waits until its deadline.",
                    t.summary
                ),
                rating: OUTAGE,
                // The answer carries numbers and the call's own values; comm is not echoed.
                host_text: false,
                max_params: 6,
                param_max_len: p_act::limits::MAX_PARAM_BYTES,
                param_pattern: None,
                positions: vec![
                    position("tgid", 10, Some(id)),
                    position("tid", 10, Some(id)),
                    position("start_time", 20, Some("^[0-9]{1,20}$")),
                    position("comm", MAX_COMM_PARAM, None),
                    position("from", t.value_max, Some(t.value_pattern)),
                    position("to", t.value_max, Some(t.value_pattern)),
                ],
                min_params: 6,
            }
        })
        .collect()
}

/// A call's parameters, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    pub tgid: i32,
    pub tid: i32,
    pub start_time: u64,
    pub comm: String,
    pub knob: Knob,
}

fn digits(s: &str) -> bool {
    !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())
}

/// `^[1-9][0-9]{0,9}$`, and an i32.
fn id(s: &str) -> Option<i32> {
    (s.len() <= 10 && digits(s) && !s.starts_with('0')).then(|| s.parse().ok()).flatten()
}

/// `^[0-9]{1,20}$`, and a u64.
fn start_time(s: &str) -> Option<u64> {
    (s.len() <= 20 && digits(s)).then(|| s.parse().ok()).flatten()
}

/// `^[0-9]+(-[0-9]+)?(,[0-9]+(-[0-9]+)?)*$`, and a CPU list.
fn cpu_list(s: &str) -> Option<CpuSet> {
    let ranges = s.split(',').all(|range| {
        let (first, last) = range.split_once('-').map_or((range, None), |(a, b)| (a, Some(b)));
        digits(first) && last.is_none_or(digits)
    });
    if !ranges || s.len() > p_act::limits::MAX_PARAM_BYTES {
        return None;
    }
    CpuSet::parse_list(s).ok()
}

/// `^-?[0-9]{1,2}$`.
fn nice(s: &str) -> Option<i32> {
    let magnitude = s.strip_prefix('-').unwrap_or(s);
    (magnitude.len() <= 2 && digits(magnitude)).then(|| s.parse().ok()).flatten()
}

/// `^(other 0|(fifo|rr) [1-9][0-9]?)$`.
fn policy(s: &str) -> Option<NewPolicy> {
    let (word, priority) = s.split_once(' ')?;
    let realtime = |p: &str| p.len() <= 2 && digits(p) && !p.starts_with('0');
    let policy = match word {
        "other" if priority == "0" => Policy::Other,
        "fifo" if realtime(priority) => Policy::Fifo,
        "rr" if realtime(priority) => Policy::Rr,
        _ => return None,
    };
    NewPolicy::from_parts(policy, priority.parse().ok()?)
}

fn values<T>(from: &str, to: &str, parse: fn(&str) -> Option<T>) -> Option<Values<T>> {
    Some(Values { from: parse(from)?, to: parse(to)? })
}

/// The call's parameters for the change tool `action`, if they are six and each matches its position.
#[must_use]
pub fn parse(action: &str, params: &[String]) -> Option<Target> {
    let tool = tool(action)?;
    let [tgid, tid, start, comm, from, to] = params else { return None };
    if comm.len() > MAX_COMM_PARAM {
        return None;
    }
    let knob = match tool.kind {
        Kind::Affinity => Knob::Affinity(values(from, to, cpu_list)?),
        Kind::Nice => Knob::Nice(values(from, to, nice)?),
        Kind::Policy => Knob::Policy(values(from, to, policy)?),
    };
    Some(Target { tgid: id(tgid)?, tid: id(tid)?, start_time: start_time(start)?, comm: comm.clone(), knob })
}

/// How a call of the change tool `action` rates, from its own `from` and `to`; parameters that do not parse rate as
/// the worst case. `None` for an action that is not a change tool.
#[must_use]
pub fn rate(action: &str, params: &[String]) -> Option<Rating> {
    tool(action)?;
    let Some(target) = parse(action, params) else { return Some(OUTAGE) };
    Some(match target.knob {
        Knob::Affinity(_) | Knob::Nice(_) => BRIEF,
        Knob::Policy(Values { from, to }) => match (from, to) {
            (_, NewPolicy::Other) => BRIEF,
            (NewPolicy::Fifo(was), NewPolicy::Fifo(now)) | (NewPolicy::Rr(was), NewPolicy::Rr(now)) if now < was => {
                BRIEF
            }
            _ => OUTAGE,
        },
    })
}

#[derive(Serialize)]
struct Body<'a> {
    schema_version: u32,
    login: &'a str,
    call_id: &'a str,
    tgid: i32,
    tid: i32,
    start_time: u64,
    comm: &'a str,
    #[serde(flatten)]
    knob: &'a Knob,
}

/// The act of `target` for `login`, posted to the change socket at `socket`, and how it ended.
pub(super) fn perform(
    socket: &Path,
    login: &str,
    call_id: &str,
    timeout: Duration,
    target: &Target,
) -> (Outcome, String) {
    let body = Body {
        schema_version: SCHEMA_VERSION,
        login,
        call_id,
        tgid: target.tgid,
        tid: target.tid,
        start_time: target.start_time,
        comm: &target.comm,
        knob: &target.knob,
    };
    let Ok(body) = serde_json::to_string(&body) else { return (Outcome::Unavailable, "body:unwritten".into()) };
    ended(crate::client::post(socket, "/act", &body, timeout), &socket.display().to_string(), call_id)
}

/// What the agent is told of the daemon's answer, and the code for the log. A 4xx comes before the daemon acts.
fn ended(reply: Result<Reply, GetError>, at: &str, call_id: &str) -> (Outcome, String) {
    let reply = match reply {
        Ok(reply) => reply,
        Err(why @ GetError::NotSent(_)) => return (Outcome::Unavailable, format!("daemon:{at}:{why}")),
        Err(why @ GetError::NoAnswer(_)) => return (Outcome::Failed, format!("daemon:{at}:{why}")),
    };
    let status = || format!("daemon:{at}:status:{}:{}", reply.status, reply.check());
    match reply.status {
        200 if is_done(&reply.body, call_id) => super::answered(&reply.body),
        200 => (Outcome::Failed, format!("daemon:{at}:answer:not-done")),
        422 => match class(&reply.body) {
            Some(Class::NotAllowed) => (Outcome::Refused(Why::NotAllowed), format!("daemon:refused:{}", reply.check())),
            Some(Class::Invalid) => (Outcome::Refused(Why::Invalid), format!("daemon:refused:{}", reply.check())),
            Some(Class::Unavailable) => (Outcome::Unavailable, format!("daemon:refused:{}", reply.check())),
            None => (Outcome::Unavailable, status()),
        },
        400..=499 => (Outcome::Unavailable, status()),
        _ => (Outcome::Failed, status()),
    }
}

/// Whether `body` is a done reply to `call_id`.
fn is_done(body: &str, call_id: &str) -> bool {
    serde_json::from_str::<serde_json::Value>(body)
        .is_ok_and(|v| v["schema_version"] == SCHEMA_VERSION && v["result"] == "done" && v["call_id"] == call_id)
}

/// The class a refusal's body names.
fn class(body: &str) -> Option<Class> {
    let v = serde_json::from_str::<serde_json::Value>(body).ok()?;
    Class::from_word(v["error"]["class"].as_str()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(from: &str, to: &str) -> Vec<String> {
        ["4242", "4243", "987654", "worker", from, to].map(str::to_owned).to_vec()
    }

    #[test]
    fn each_case_of_the_operators_table_rates_as_decided() {
        let rows = [
            ("affinity", "player set affinity", "0-3", "2", BRIEF),
            ("nice up", "player set nice", "0", "5", BRIEF),
            ("nice down", "player set nice", "5", "-3", BRIEF),
            ("leaving realtime", "player set policy", "fifo 10", "other 0", BRIEF),
            ("lowering a realtime priority", "player set policy", "rr 20", "rr 10", BRIEF),
            ("into realtime", "player set policy", "other 0", "fifo 10", OUTAGE),
            ("raising a realtime priority", "player set policy", "fifo 10", "fifo 20", OUTAGE),
            ("fifo and rr swapped", "player set policy", "rr 20", "fifo 10", OUTAGE),
        ];
        for (case, action, from, to, rating) in rows {
            assert_eq!(rate(action, &call(from, to)), Some(rating), "{case}");
        }
    }

    #[test]
    fn parameters_that_do_not_parse_rate_as_outage() {
        for (action, params) in [
            ("player set nice", call("0", "five")),
            ("player set affinity", call("0-3", "")),
            ("player set nice", vec!["4242".into()]),
            ("player set nice", call("0", "5").into_iter().chain(["x".into()]).collect()),
            ("player set policy", call("other 0", "fifo 0")),
            ("player set policy", call("other 0", "batch 0")),
        ] {
            assert_eq!(rate(action, &params), Some(OUTAGE), "{params:?}");
            assert!(parse(action, &params).is_none(), "{params:?}");
        }
        let mut zero_tid = call("0", "5");
        zero_tid[1] = "0".into();
        assert_eq!(rate("player set nice", &zero_tid), Some(OUTAGE));
        assert_eq!(rate("player host", &[]), None);
    }
}
