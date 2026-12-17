//! The tools of the unit acts and the undo: the acts of the CLI that are not a thread's own change, through the daemon's
//! change socket (`POST /unit`, `POST /undo`, `crate::manage`). Parameters by position.
//!
//! | Tool | Positions | Rating |
//! |---|---|---|
//! | `player_start`, `player_restart` | `ws`, `unit` | open, lasting, outage |
//! | `player_stop`, `player_disable` | `ws`, `unit` | open, recoverable, outage |
//! | `player_enable`, `player_enable_replace` | `ws`, `unit` | open, lasting, outage |
//! | `player_tune_unit` | `ws`, `unit`, `affinity`, `policy`, `priority`, `nice` | open, recoverable, outage |
//! | `player_debug` | `ws`, `unit`, `preset` | secret, lasting, outage |
//! | `player_debug_clear` | `ws`, `unit` | open, recoverable, brief |
//! | `player_undo` | `id` (optional) | open, recoverable, outage |
//!
//! The ratings are the operator's decision D7 (one table whoever asks): a start, a restart and an enable run a command
//! the call does not show, so they are lasting; a debug wrapper reads the traced process or holds it, so it is rated at
//! the top of exposure too; lingering and replacing a link are rated at the top, so they always ask. Stop, a unit's
//! tuning and an undo are D7's rows as they stand (an undo as the act it reverts, which the service cannot see when it
//! rates, so the worst case of its own kind). A disable has no D7 row: it is rated by R4's scale, outage, on the stricter
//! side. Only taking a wrapper away is brief. A unit's tuning rates outage whatever it sets: it writes a file that
//! outlives the call. The operator's rating of the thread acts (Q1) covers those three tools only.
//!
//! In `player_tune_unit` a position that is not set is the empty string; at least one of the four values is set, and
//! `priority` only with a realtime policy (the daemon refuses the rest, as it does for the CLI).

use std::path::Path;
use std::time::Duration;

use p_act::rating::Rating;
use p_act::service::outcome::{Outcome, Why};
use p_act::service::{ParamSpec, ToolSpec};
use serde_json::{Value, json};

use p_act::rating::{Damage, Disruption, Exposure};

use super::change::{BRIEF, OUTAGE};
use crate::authz::Class;
use crate::client::{GetError, Reply};
use crate::view::SCHEMA_VERSION;
use crate::workspaces;

/// What a tool does.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Verb(&'static str),
    Tune,
    Debug,
    DebugClear,
    Undo,
}

struct Tool {
    action: &'static str,
    kind: Kind,
    rating: Rating,
    summary: &'static str,
}

/// What runs a command the call does not show: open, lasting, outage (D7's row for start, restart and enable).
const LASTING_OUTAGE: Rating = Rating::new(Exposure::Open, Damage::Lasting, Disruption::Outage);
/// A debug wrapper reads the traced process or holds it: secret, lasting, outage.
const SECRET_OUTAGE: Rating = Rating::new(Exposure::Secret, Damage::Lasting, Disruption::Outage);

const TOOLS: [Tool; 10] = [
    Tool {
        action: "player start",
        kind: Kind::Verb("start"),
        rating: LASTING_OUTAGE,
        summary: "Starts a unit of one of your workspaces in your own user manager, linking it first. Rates open, lasting, outage",
    },
    Tool {
        action: "player stop",
        kind: Kind::Verb("stop"),
        rating: OUTAGE,
        summary: "Stops a running unit of your workspaces. A stop is not undone by the daemon. Rates outage",
    },
    Tool {
        action: "player restart",
        kind: Kind::Verb("restart"),
        rating: LASTING_OUTAGE,
        summary: "Restarts a unit of your workspaces, linking it first. Rates open, lasting, outage",
    },
    Tool {
        action: "player enable",
        kind: Kind::Verb("enable"),
        rating: LASTING_OUTAGE,
        summary: "Links a unit of your workspaces into your user manager and enables it. A link to another file of that \
                  name is refused. Rates open, lasting, outage",
    },
    Tool {
        action: "player enable replace",
        kind: Kind::Verb("force-enable"),
        rating: LASTING_OUTAGE,
        summary: "As player_enable, replacing a link to another file of that name (never a file). Rates open, lasting, outage",
    },
    Tool {
        action: "player disable",
        kind: Kind::Verb("disable"),
        rating: OUTAGE,
        summary: "Disables a unit of your workspaces and takes its link away. Rates outage",
    },
    Tool {
        action: "player tune unit",
        kind: Kind::Tune,
        rating: OUTAGE,
        summary: "Writes the tuning keys of a unit of your workspaces (CPUAffinity, CPUSchedulingPolicy, \
                  CPUSchedulingPriority, Nice) into its file and applies them to the running threads that still carry \
                  the old setting. An empty string leaves a value as it is; at least one is set. Rates outage",
    },
    Tool {
        action: "player debug",
        kind: Kind::Debug,
        rating: SECRET_OUTAGE,
        summary: "Puts a debug wrapper (a preset such as strace, or an id the site configured) in front of a unit's \
                  command, from its next start. Rates secret, lasting, outage",
    },
    Tool {
        action: "player debug clear",
        kind: Kind::DebugClear,
        rating: BRIEF,
        summary: "Takes the debug wrapper away that player_debug put in front of a unit's command. Rates brief",
    },
    Tool {
        action: "player undo",
        kind: Kind::Undo,
        rating: OUTAGE,
        summary: "Puts back the value your own last change of a thread replaced, or the change whose call starts with id \
                  (eight characters or more). Refused where the old value is not one the rules allow. Rates outage",
    },
];

fn tool(action: &str) -> Option<&'static Tool> {
    TOOLS.iter().find(|t| t.action == action)
}

/// Whether `action` is one of these tools.
#[must_use]
pub fn is_manage(action: &str) -> bool {
    tool(action).is_some()
}

const WS: &str = "^[A-Za-z0-9_][A-Za-z0-9_.-]{0,63}$";
const UNIT: &str = r"^[A-Za-z0-9_:][A-Za-z0-9_.:-]{0,246}\.service$";
const CPUS: &str = "^([0-9]+(-[0-9]+)?(,[0-9]+(-[0-9]+)?)*)?$";
const POLICY: &str = "^(other|fifo|rr)?$";
const PRIORITY: &str = "^([0-9]{1,2})?$";
const NICE: &str = "^(-?[0-9]{1,2})?$";
const PRESET: &str = "^[A-Za-z0-9_-]{1,32}$";
const ID: &str = "^[0-9a-f-]{8,36}$";

fn position(name: &str, max_len: usize, pattern: &str) -> ParamSpec {
    ParamSpec { name: name.into(), max_len, pattern: Some(pattern.to_owned()), narrowable: false }
}

fn positions(kind: Kind) -> (Vec<ParamSpec>, usize) {
    let unit = || vec![position("ws", 64, WS), position("unit", 255, UNIT)];
    match kind {
        Kind::Verb(_) | Kind::DebugClear => (unit(), 2),
        Kind::Tune => (
            [
                unit(),
                vec![
                    position("affinity", 512, CPUS),
                    position("policy", 5, POLICY),
                    position("priority", 2, PRIORITY),
                    position("nice", 3, NICE),
                ],
            ]
            .concat(),
            2,
        ),
        Kind::Debug => ([unit(), vec![position("preset", 32, PRESET)]].concat(), 3),
        Kind::Undo => (vec![position("id", 36, ID)], 0),
    }
}

/// The tools' listings.
pub(super) fn tool_specs() -> Vec<ToolSpec> {
    TOOLS
        .iter()
        .map(|t| {
            let [exposure, damage, disruption] = super::word(t.rating);
            let (positions, min_params) = positions(t.kind);
            ToolSpec {
                action: t.action.into(),
                title: t.action.into(),
                description: format!(
                    "Rated (worst case): exposure {exposure}, damage {damage}, disruption {disruption}. {}. {}Your \
                     person may be asked; the call waits until its deadline.",
                    t.summary,
                    if t.kind == Kind::Undo { "" } else { "ws is a workspace's name, unit a unit file's. " }
                ),
                rating: t.rating,
                // Names of workspaces, units, files and values come from the person's own files.
                host_text: true,
                max_params: positions.len(),
                param_max_len: p_act::limits::MAX_PARAM_BYTES,
                param_pattern: None,
                positions,
                min_params,
            }
        })
        .collect()
}

/// A call's parameters, parsed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Call {
    /// A verb on a unit: `start`, `stop`, `restart`, `enable`, `disable`, `force-enable`.
    Verb { verb: &'static str, ws: String, unit: String },
    /// The tuning keys of a unit.
    Tune {
        ws: String,
        unit: String,
        affinity: Option<String>,
        policy: Option<String>,
        priority: Option<u8>,
        nice: Option<i32>,
    },
    /// A debug wrapper in front of a unit's command.
    Debug { ws: String, unit: String, preset: String },
    /// The wrapper taken away.
    DebugClear { ws: String, unit: String },
    /// The person's last change, or the one whose call starts with `id`.
    Undo { id: Option<String> },
}

fn name_of(ws: &str, unit: &str) -> bool {
    workspaces::valid_name(ws) && workspaces::valid_unit(unit)
}

fn set(s: &str) -> Option<String> {
    (!s.is_empty()).then(|| s.to_owned())
}

/// The call's parameters for the tool `action`, if they fit its positions.
#[must_use]
pub fn parse(action: &str, params: &[String]) -> Option<Call> {
    let tool = tool(action)?;
    let units = |n: usize| -> Option<(String, String)> {
        (params.len() == n && name_of(&params[0], &params[1])).then(|| (params[0].clone(), params[1].clone()))
    };
    Some(match tool.kind {
        Kind::Verb(verb) => {
            let (ws, unit) = units(2)?;
            Call::Verb { verb, ws, unit }
        }
        Kind::DebugClear => {
            let (ws, unit) = units(2)?;
            Call::DebugClear { ws, unit }
        }
        Kind::Debug => {
            let (ws, unit) = units(3)?;
            let preset = &params[2];
            let fit = !preset.is_empty()
                && preset.len() <= 32
                && preset.bytes().all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b));
            Call::Debug { ws, unit, preset: fit.then(|| preset.clone())? }
        }
        Kind::Tune => {
            let (ws, unit) = (params.len() >= 2 && params.len() <= 6 && name_of(&params[0], &params[1]))
                .then(|| (params[0].clone(), params[1].clone()))?;
            let at = |i: usize| params.get(i).map_or("", String::as_str);
            let affinity = set(at(2));
            if let Some(list) = &affinity {
                let ranges = list.split(',').all(|range| {
                    let (a, b) = range.split_once('-').map_or((range, None), |(a, b)| (a, Some(b)));
                    let digits = |s: &str| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit());
                    digits(a) && b.is_none_or(digits)
                });
                if !ranges || p_roc::CpuSet::parse_list(list).ok()?.is_empty() {
                    return None;
                }
            }
            let policy = set(at(3)).filter(|p| matches!(p.as_str(), "other" | "fifo" | "rr"));
            if !at(3).is_empty() && policy.is_none() {
                return None;
            }
            let priority = match at(4) {
                "" => None,
                p if p.len() <= 2 && p.bytes().all(|b| b.is_ascii_digit()) => Some(p.parse::<u8>().ok()?),
                _ => return None,
            };
            let nice = match at(5) {
                "" => None,
                n => {
                    let magnitude = n.strip_prefix('-').unwrap_or(n);
                    (magnitude.len() <= 2 && !magnitude.is_empty() && magnitude.bytes().all(|b| b.is_ascii_digit()))
                        .then(|| n.parse::<i32>().ok())
                        .flatten()
                        .map(Some)?
                }
            };
            if affinity.is_none() && policy.is_none() && priority.is_none() && nice.is_none() {
                return None;
            }
            Call::Tune { ws, unit, affinity, policy, priority, nice }
        }
        Kind::Undo => match params {
            [] => Call::Undo { id: None },
            [id] if (8..=36).contains(&id.len())
                && id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-') =>
            {
                Call::Undo { id: Some(id.clone()) }
            }
            _ => return None,
        },
    })
}

/// How a call of the tool `action` rates: the tool's own rating, and the worst case for parameters that do not parse.
/// `None` for an action that is not one of these tools.
#[must_use]
pub fn rate(action: &str, params: &[String]) -> Option<Rating> {
    let tool = tool(action)?;
    Some(if parse(action, params).is_some() { tool.rating } else { OUTAGE })
}

/// The body posted to the change socket for `call`, and its path.
fn body_of(login: &str, call_id: &str, call: &Call) -> (&'static str, Value) {
    let mut body = json!({ "schema_version": SCHEMA_VERSION, "login": login, "call_id": call_id });
    let mut with = |members: Value| {
        for (key, value) in members.as_object().into_iter().flatten() {
            body[key] = value.clone();
        }
    };
    let path = match call {
        Call::Verb { verb, ws, unit } => {
            with(json!({ "op": verb, "ws": ws, "unit": unit }));
            "/unit"
        }
        Call::Tune { ws, unit, affinity, policy, priority, nice } => {
            with(json!({ "op": "tune", "ws": ws, "unit": unit }));
            for (key, value) in [
                ("affinity", json!(affinity)),
                ("policy", json!(policy)),
                ("priority", json!(priority)),
                ("nice", json!(nice)),
            ] {
                if !value.is_null() {
                    body[key] = value;
                }
            }
            "/unit"
        }
        Call::Debug { ws, unit, preset } => {
            with(json!({ "op": "debug", "ws": ws, "unit": unit, "preset": preset }));
            "/unit"
        }
        Call::DebugClear { ws, unit } => {
            with(json!({ "op": "debug-clear", "ws": ws, "unit": unit }));
            "/unit"
        }
        Call::Undo { id } => {
            with(json!({ "op": "undo" }));
            if let Some(id) = id {
                body["id"] = id.clone().into();
            }
            "/undo"
        }
    };
    (path, body)
}

/// The act of `call` for `login`, posted to the change socket at `socket`, and how it ended.
pub(super) fn perform(socket: &Path, login: &str, call_id: &str, timeout: Duration, call: &Call) -> (Outcome, String) {
    let (path, body) = body_of(login, call_id, call);
    let Ok(body) = serde_json::to_string(&body) else { return (Outcome::Unavailable, "body:unwritten".into()) };
    let undo = matches!(call, Call::Undo { .. });
    ended(crate::client::post(socket, path, &body, timeout), &socket.display().to_string(), call_id, undo)
}

/// What the agent is told of the daemon's answer, and the code for the log. A 4xx comes before the daemon acts.
fn ended(reply: Result<Reply, GetError>, at: &str, call_id: &str, undo: bool) -> (Outcome, String) {
    let reply = match reply {
        Ok(reply) => reply,
        Err(why @ GetError::NotSent(_)) => return (Outcome::Unavailable, format!("daemon:{at}:{why}")),
        Err(why @ GetError::NoAnswer(_)) => return (Outcome::Failed, format!("daemon:{at}:{why}")),
    };
    let status = || format!("daemon:{at}:status:{}:{}", reply.status, reply.check());
    let record = serde_json::from_str::<Value>(&reply.body).ok();
    let is_record = record.as_ref().is_some_and(|v| v.is_object() && v.get("error").is_none());
    let is_done = record.as_ref().is_some_and(|v| v["call_id"] == call_id && v["result"] == "done");
    match reply.status {
        200 if is_record && (!undo || is_done) => super::answered(&reply.body),
        200 => (Outcome::Failed, format!("daemon:{at}:answer:not-done")),
        422 => {
            let class = record.as_ref().and_then(|v| v["error"]["class"].as_str()).and_then(Class::from_word);
            let outcome = match class {
                Some(Class::NotAllowed) => Outcome::Refused(Why::NotAllowed),
                Some(Class::Unavailable) => Outcome::Unavailable,
                // A check the helper names (a conflict, a unit that does not run): the request as it stands is declined.
                Some(Class::Invalid) | None => Outcome::Refused(Why::Invalid),
            };
            (outcome, format!("daemon:refused:{}", reply.check()))
        }
        // The values do not make a tuning the daemon takes (a realtime policy with no priority): the call is wrong.
        400 => (Outcome::Refused(Why::Invalid), format!("daemon:refused:{}", reply.check())),
        // The user manager or logind is not there, or the account has requests running: nothing was done.
        503 | 401..=499 => (Outcome::Unavailable, status()),
        _ => (Outcome::Failed, status()),
    }
}
