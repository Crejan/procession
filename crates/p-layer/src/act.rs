//! The body of `POST /act` on the change socket, and the replies to it. The socket's head checks are `server`'s.
//!
//! A request is one JSON object of at most [`MAX_BODY_BYTES`]; every member is required and no other is
//! allowed. `knob` names the knob, and `from` and `to` are its values at the top level, typed by it:
//!
//! ```json
//! {"schema_version":1,"login":"jan","call_id":"3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f","tgid":4242,"tid":4243,
//!  "start_time":987654,"comm":"worker","knob":"affinity","from":"0-3","to":"2-3"}
//! {"schema_version":1,"login":"jan","call_id":"3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f","tgid":4242,"tid":4243,
//!  "start_time":987654,"comm":"worker","knob":"nice","from":0,"to":5}
//! {"schema_version":1,"login":"jan","call_id":"3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f","tgid":4242,"tid":4243,
//!  "start_time":987654,"comm":"worker","knob":"policy","from":{"policy":"other","priority":0},
//!  "to":{"policy":"fifo","priority":10}}
//! ```
//!
//! - `schema_version` is 1; `call_id` is a UUID in the form of p-act's `CallId`; `tgid` and `tid` are i32 above 0;
//!   `start_time` is a u64; `comm` is at most 1024 bytes, as the threads view shows it.
//! - affinity: CPU lists (`CpuSet::parse_list`). nice: i32. policy: `other`, `fifo` or `rr` with a u8 priority,
//!   `other` only at 0.
//! - A value out of its range is not malformed: [`Request::authorize`] refuses it by the table's name.
//!
//! Replies, each with `Content-Type: application/json`:
//!
//! ```json
//! 200 {"schema_version":1,"result":"done","call_id":"3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f","knob":"affinity",
//!      "from":"0-3","to":"2-3","effective":"2"}
//! 422 {"schema_version":1,"error":{"check":"nice_below_limit","class":"refused/not-allowed","message":"..."}}
//! 400 {"schema_version":1,"error":{"check":"malformed","message":"the request is malformed"}}
//! 500 {"schema_version":1,"error":{"check":"failed","message":"the act may have happened; the journal has the call"}}
//! ```
//!
//! `effective` has the type of `from` and `to`. A refusal's `check` is [`Refusal::as_str`], its `class`
//! [`Class::as_str`]. A malformed request has no class; its reason goes to the log only.

use axum::http::StatusCode;
use p_roc::change::Change;
use p_roc::task::ThreadFacts;
use p_roc::{CpuSet, Policy};
use serde::de::{DeserializeOwned, Error as _};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::authz::{self, Action, Class, Decision, Facts, NewPolicy, Refusal, Role};
use crate::view::{self, SCHEMA_VERSION};

/// The bound of a request body.
pub const MAX_BODY_BYTES: usize = 4096;

/// The bound of `comm` in a request.
pub const MAX_COMM_BYTES: usize = 1024;

/// A well-formed act. Its values are not yet checked against their ranges.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Request {
    /// The person's login, as the service saw it.
    pub login: String,
    /// The call, a UUID in the form of p-act's `CallId`.
    pub call_id: String,
    /// The process.
    pub tgid: i32,
    /// The thread.
    pub tid: i32,
    /// The thread's start time, as the threads view shows it.
    pub start_time: u64,
    /// The thread's name, as the threads view shows it.
    pub comm: String,
    /// The knob and its values.
    pub knob: Knob,
}

/// The knob of an act, with the value shown to the person and the one asked for.
#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
#[serde(tag = "knob", rename_all = "snake_case")]
pub enum Knob {
    /// The CPU affinity.
    Affinity(Values<CpuSet>),
    /// The nice value.
    Nice(Values<i32>),
    /// The policy and its priority.
    Policy(Values<NewPolicy>),
}

/// `from` and `to` of a knob.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Values<T> {
    /// The value shown to the person; the act writes only while the live value is this.
    pub from: T,
    /// The value asked for.
    pub to: T,
}

impl Knob {
    /// What the table decides on: the value asked for.
    #[must_use]
    pub fn action(&self) -> Action {
        match self {
            Self::Affinity(v) => Action::SetAffinity(v.to.clone()),
            Self::Nice(v) => Action::SetNice(v.to),
            Self::Policy(v) => Action::SetPolicy(v.to),
        }
    }
}

impl Request {
    /// Whether `stat_comm`, the name of a `stat` line, is shown as this request's `comm`.
    #[must_use]
    pub fn names_comm(&self, stat_comm: &str) -> bool {
        view::shown_comm(stat_comm) == self.comm
    }

    /// The change to apply, if the table allows it. The only way to a [`Change`], so no value reaches it unchecked.
    ///
    /// # Errors
    /// The table's refusal. A nice `from` outside i8 is `value_moved`: no live value can equal it.
    pub fn authorize(&self, person_uid: u32, target: &ThreadFacts, facts: &Facts) -> Result<Change, Refusal> {
        self.authorize_as(Role::Person(person_uid), target, facts)
    }

    /// [`Request::authorize`] for `role`: an administrator is bound by the table's rows for a value, not by those
    /// for the thread's owner or the target's limits.
    ///
    /// # Errors
    /// As [`Request::authorize`].
    pub fn authorize_as(&self, role: Role, target: &ThreadFacts, facts: &Facts) -> Result<Change, Refusal> {
        if let Decision::Refused(r) = authz::decide_as(role, target, &self.knob.action(), facts) {
            return Err(r);
        }
        let tid = self.tid;
        Ok(match &self.knob {
            Knob::Affinity(v) => Change::SetAffinity { tid, from: v.from.clone(), to: v.to.clone() },
            Knob::Nice(v) => Change::SetNice {
                tid,
                from: i8::try_from(v.from).map_err(|_| Refusal::ValueMoved)?,
                to: i8::try_from(v.to).map_err(|_| Refusal::InvalidValue)?,
            },
            Knob::Policy(v) => Change::SetPolicy { tid, from: v.from.parts(), to: v.to.parts() },
        })
    }
}

/// A body that is not a well-formed act, with a short reason for the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Malformed(pub String);

impl std::fmt::Display for Malformed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Malformed {}

/// `body` as an act.
///
/// # Errors
/// [`Malformed`]: over [`MAX_BODY_BYTES`], not JSON, a member unknown, missing, duplicated or of the wrong type, a
/// bad CPU list or policy, `other` with a priority, a bad `call_id`, `tgid` or `tid`, an over-long `comm`, or a
/// `schema_version` other than 1.
pub fn parse(body: &[u8]) -> Result<Request, Malformed> {
    if body.len() > MAX_BODY_BYTES {
        return Err(Malformed(format!("body over {MAX_BODY_BYTES} bytes")));
    }
    match serde_json::from_slice::<Wire>(body).map_err(|e| Malformed(e.to_string()))? {
        Wire::Affinity(b) => b.into_request(Knob::Affinity),
        Wire::Nice(b) => b.into_request(Knob::Nice),
        Wire::Policy(b) => b.into_request(Knob::Policy),
    }
}

#[derive(Deserialize)]
#[serde(tag = "knob", rename_all = "snake_case")]
enum Wire {
    Affinity(Body<CpuSet>),
    Nice(Body<i32>),
    Policy(Body<NewPolicy>),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields, bound = "T: DeserializeOwned")]
struct Body<T> {
    schema_version: u32,
    login: String,
    call_id: String,
    tgid: i32,
    tid: i32,
    start_time: u64,
    comm: String,
    from: T,
    to: T,
}

impl<T> Body<T> {
    fn into_request(self, knob: fn(Values<T>) -> Knob) -> Result<Request, Malformed> {
        let bad = |what: &str| Err(Malformed(what.to_owned()));
        if self.schema_version != SCHEMA_VERSION {
            return bad("schema_version is not 1");
        }
        if !is_call_id(&self.call_id) {
            return bad("call_id is not a version 4 UUID in lower case");
        }
        if self.tgid <= 0 || self.tid <= 0 {
            return bad("tgid or tid is not above 0");
        }
        if self.comm.len() > MAX_COMM_BYTES {
            return bad("comm over 1024 bytes");
        }
        Ok(Request {
            login: self.login,
            call_id: self.call_id,
            tgid: self.tgid,
            tid: self.tid,
            start_time: self.start_time,
            comm: self.comm,
            knob: knob(Values { from: self.from, to: self.to }),
        })
    }
}

/// The rule of `p_act::call::CallId::parse`, which the build without the feature `service` does not have.
pub(crate) fn is_call_id(s: &str) -> bool {
    let b = s.as_bytes();
    b.len() == 36
        && b.iter().enumerate().all(|(i, &c)| match i {
            8 | 13 | 18 | 23 => c == b'-',
            14 => c == b'4',
            19 => matches!(c, b'8' | b'9' | b'a' | b'b'),
            _ => c.is_ascii_digit() || (b'a'..=b'f').contains(&c),
        })
}

/// A policy on the wire: `{"policy":"fifo","priority":10}`.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct PolicyWire {
    policy: Policy,
    priority: u8,
}

impl Serialize for NewPolicy {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let (policy, priority) = self.parts();
        PolicyWire { policy, priority }.serialize(s)
    }
}

impl<'de> Deserialize<'de> for NewPolicy {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let w = PolicyWire::deserialize(d)?;
        NewPolicy::from_parts(w.policy, w.priority)
            .ok_or_else(|| D::Error::custom(format!("policy {} {} is not offered", w.policy.short(), w.priority)))
    }
}

/// A reply's status and JSON body.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Reply {
    /// The HTTP status.
    pub status: StatusCode,
    /// The JSON body.
    pub body: String,
}

/// `effective` of a done reply, in the type of its knob.
#[derive(Serialize)]
#[serde(untagged)]
enum Effective {
    Cpus(CpuSet),
    Nice(i32),
    Policy(NewPolicy),
}

#[derive(Serialize)]
struct Done<'a> {
    schema_version: u32,
    result: &'static str,
    call_id: &'a str,
    #[serde(flatten)]
    knob: &'a Knob,
    effective: Effective,
}

/// 200 for `request`, done, with `read_back` (p-roc's `Applied::Done`) as the effective value.
///
/// # Errors
/// Why `read_back` does not parse as a value of the request's knob.
pub fn done(request: &Request, read_back: &str) -> Result<Reply, String> {
    let effective = effective(&request.knob, read_back)
        .ok_or_else(|| format!("the read-back {read_back:?} is not a value of the knob"))?;
    let body = Done {
        schema_version: SCHEMA_VERSION,
        result: "done",
        call_id: &request.call_id,
        knob: &request.knob,
        effective,
    };
    let body = serde_json::to_string(&body).map_err(|e| e.to_string())?;
    Ok(Reply { status: StatusCode::OK, body })
}

/// 200 for the done act on an IRQ's affinity, `read_back` being the value read after the write. `effective` is the
/// CPUs the kernel runs the IRQ on, where it tells (`effective_affinity_list`), and `note` what undoing it does not
/// restore.
///
/// ```json
/// 200 {"schema_version":1,"result":"done","call_id":"...","knob":"irq_affinity","irq":45,"from":"0-3","to":"2",
///      "effective":"2","effective_affinity":"2","note":"..."}
/// ```
///
/// # Errors
/// Why the body does not serialize.
pub fn irq_done(
    call_id: &str,
    irq: u32,
    from: &CpuSet,
    to: &CpuSet,
    read_back: &str,
    kernel_effective: Option<&CpuSet>,
    note: Option<&str>,
) -> Result<Reply, String> {
    let mut body = serde_json::json!({
        "schema_version": SCHEMA_VERSION, "result": "done", "call_id": call_id, "knob": IRQ_AFFINITY, "irq": irq,
        "from": from, "to": to, "effective": read_back,
    });
    if let Some(cpus) = kernel_effective {
        body["effective_affinity"] = serde_json::json!(cpus);
    }
    if let Some(note) = note {
        body["note"] = note.into();
    }
    Ok(Reply { status: StatusCode::OK, body: serde_json::to_string(&body).map_err(|e| e.to_string())? })
}

/// The knob's name in the reply and the journal for an IRQ's affinity.
pub const IRQ_AFFINITY: &str = "irq_affinity";

/// The read-back text of p-roc's `Change::live`: a CPU list, a nice value, or `fifo 50`.
fn effective(knob: &Knob, read_back: &str) -> Option<Effective> {
    Some(match knob {
        Knob::Affinity(_) => Effective::Cpus(CpuSet::parse_list(read_back).ok()?),
        Knob::Nice(_) => Effective::Nice(read_back.parse().ok()?),
        Knob::Policy(_) => {
            let (policy, priority) = read_back.split_once(' ')?;
            Effective::Policy(NewPolicy::from_parts(Policy::from_short(policy)?, priority.parse().ok()?)?)
        }
    })
}

/// 422 with the refusal's name and class.
#[must_use]
pub fn refused(refusal: Refusal, message: &str) -> Reply {
    error(StatusCode::UNPROCESSABLE_ENTITY, refusal.as_str(), Some(refusal.class()), message)
}

/// 400, `malformed`. The reason is for the log, not the reply.
#[must_use]
pub fn malformed() -> Reply {
    error(StatusCode::BAD_REQUEST, "malformed", None, "the request is malformed")
}

/// 500, `failed`: the act may have happened. The cause is for the log, not the reply.
#[must_use]
pub fn failed() -> Reply {
    error(StatusCode::INTERNAL_SERVER_ERROR, "failed", None, "the act may have happened; the journal has the call")
}

fn error(status: StatusCode, check: &str, class: Option<Class>, message: &str) -> Reply {
    let mut error = serde_json::json!({ "check": check, "message": message });
    if let Some(class) = class {
        error["class"] = class.as_str().into();
    }
    Reply { status, body: serde_json::json!({ "schema_version": SCHEMA_VERSION, "error": error }).to_string() }
}

#[cfg(test)]
mod tests {
    use super::*;
    use authz::{AllowedCpus, TargetLimits};
    use p_roc::limits::Value;
    use p_roc::task::{Ids, Scheduling};
    use serde_json::{Value as Json, json};

    const ME: u32 = 1000;
    const CALL: &str = "3f1c2a4e-9b7d-4c2e-8f10-2a3b4c5d6e7f";

    fn request(knob: &str, from: &Json, to: &Json) -> Json {
        json!({
            "schema_version": 1, "login": "jan", "call_id": CALL, "tgid": 4242, "tid": 4243,
            "start_time": 987_654, "comm": "worker", "knob": knob, "from": from, "to": to,
        })
    }

    fn nice(from: i64, to: i64) -> Json {
        request("nice", &json!(from), &json!(to))
    }

    fn policy(word: &str, priority: u64) -> Json {
        json!({ "policy": word, "priority": priority })
    }

    fn parsed(body: &Json) -> Result<Request, Malformed> {
        parse(body.to_string().as_bytes())
    }

    fn with(mut body: Json, key: &str, value: Json) -> Json {
        body[key] = value;
        body
    }

    fn without(mut body: Json, key: &str) -> Json {
        body.as_object_mut().unwrap().remove(key);
        body
    }

    fn cpus(list: &str) -> CpuSet {
        CpuSet::parse_list(list).unwrap()
    }

    fn mine() -> ThreadFacts {
        let me = Ids { real: ME, effective: ME, saved: ME, filesystem: ME };
        ThreadFacts {
            tgid: 4242,
            tid: 4243,
            uids: me,
            start_time: 987_654,
            stat_comm: "worker".into(),
            status_name: "worker".into(),
            scheduling: Scheduling { policy: Policy::Other, rt_priority: 0, nice: 0 },
            cpus: cpus("0-3"),
            kthread: false,
        }
    }

    fn facts() -> Facts {
        let soft = TargetLimits::Soft { nice: Value::Finite(20), rtprio: Value::Finite(50) };
        Facts { allowed: AllowedCpus::Cpus(CpuSet::new()), online: cpus("0-3"), limits: soft }
    }

    fn authorized(body: &Json) -> Result<Change, Refusal> {
        parsed(body).unwrap().authorize(ME, &mine(), &facts())
    }

    #[test]
    fn the_documented_examples_parse_to_their_actions() {
        let cases = [
            (request("affinity", &json!("0-3"), &json!("2-3")), Action::SetAffinity(cpus("2-3"))),
            (nice(0, 5), Action::SetNice(5)),
            (request("policy", &policy("other", 0), &policy("fifo", 10)), Action::SetPolicy(NewPolicy::Fifo(10))),
        ];
        for (body, action) in cases {
            let r = parsed(&body).unwrap();
            assert_eq!(r.knob.action(), action, "{body}");
            assert_eq!((r.tgid, r.tid, r.start_time, r.call_id.as_str()), (4242, 4243, 987_654, CALL));
        }
    }

    #[test]
    fn a_body_out_of_form_is_malformed() {
        let ok = nice(0, 5);
        let cases = [
            ("unknown member", with(ok.clone(), "extra", json!(1))),
            ("missing from", without(ok.clone(), "from")),
            ("missing comm", without(ok.clone(), "comm")),
            ("missing knob", without(ok.clone(), "knob")),
            ("unknown knob", with(ok.clone(), "knob", json!("weight"))),
            ("nice as text", with(ok.clone(), "to", json!("5"))),
            ("nice as float", with(ok.clone(), "to", json!(5.0))),
            ("nice over i32", with(ok.clone(), "to", json!(1_i64 << 40))),
            ("tid as text", with(ok.clone(), "tid", json!("4243"))),
            ("tid zero", with(ok.clone(), "tid", json!(0))),
            ("tgid negative", with(ok.clone(), "tgid", json!(-1))),
            ("bad call id", with(ok.clone(), "call_id", json!(CALL.to_uppercase()))),
            ("long comm", with(ok.clone(), "comm", json!("x".repeat(MAX_COMM_BYTES + 1)))),
            ("schema 2", with(ok.clone(), "schema_version", json!(2))),
            ("bad cpu list", request("affinity", &json!("0-3"), &json!("3-1"))),
            ("cpu list as array", request("affinity", &json!("0-3"), &json!([1]))),
            ("other with priority", request("policy", &policy("other", 0), &policy("other", 1))),
            ("batch", request("policy", &policy("other", 0), &policy("batch", 0))),
            ("priority over u8", request("policy", &policy("other", 0), &policy("fifo", 256))),
            (
                "policy extra member",
                request("policy", &policy("other", 0), &json!({"policy": "rr", "priority": 1, "x": 0})),
            ),
        ];
        for (what, body) in cases {
            assert!(parsed(&body).is_err(), "{what}: {body}");
        }
        for text in ["", "null", "[]", "{\"knob\":\"nice\",\"to\":1,\"to\":2}"] {
            assert!(parse(text.as_bytes()).is_err(), "{text}");
        }
        let duplicate = ok.to_string().replacen("\"to\":5", "\"to\":5,\"to\":6", 1);
        assert!(parse(duplicate.as_bytes()).is_err(), "{duplicate}");
    }

    #[test]
    fn the_size_bound_is_4_kib() {
        let pad = |n: usize| {
            let mut b = nice(0, 5).to_string().into_bytes();
            b.resize(n, b' ');
            b
        };
        assert!(parse(&pad(MAX_BODY_BYTES)).is_ok());
        assert!(parse(&pad(MAX_BODY_BYTES + 1)).is_err());
    }

    #[test]
    fn a_value_out_of_range_parses_and_is_refused_by_the_table() {
        let cases = [
            (nice(0, 20), Refusal::InvalidValue),
            (nice(0, -21), Refusal::InvalidValue),
            (nice(0, 1000), Refusal::InvalidValue),
            (request("policy", &policy("other", 0), &policy("fifo", 0)), Refusal::InvalidValue),
            (request("policy", &policy("other", 0), &policy("rr", 100)), Refusal::InvalidValue),
            (request("affinity", &json!("0-3"), &json!("")), Refusal::CpusNotOnline),
        ];
        for (body, refusal) in cases {
            assert_eq!(authorized(&body), Err(refusal), "{body}");
        }
    }

    #[test]
    fn an_allowed_act_becomes_its_change() {
        let tid = 4243;
        assert_eq!(authorized(&nice(0, 5)), Ok(Change::SetNice { tid, from: 0, to: 5 }));
        assert_eq!(
            authorized(&request("affinity", &json!("0-3"), &json!("1"))),
            Ok(Change::SetAffinity { tid, from: cpus("0-3"), to: cpus("1") })
        );
        assert_eq!(
            authorized(&request("policy", &policy("fifo", 3), &policy("other", 0))),
            Ok(Change::SetPolicy { tid, from: (Policy::Fifo, 3), to: (Policy::Other, 0) })
        );
        assert_eq!(authorized(&nice(1000, 5)), Err(Refusal::ValueMoved));
    }

    #[test]
    fn comm_is_compared_in_the_form_the_view_shows() {
        let r = parsed(&with(nice(0, 5), "comm", json!("a\\x{ff}b"))).unwrap();
        let stat_comm = p_roc::text::from_bytes(&[b'a', 0xff, b'b']);
        assert!(r.names_comm(&stat_comm));
        assert!(!r.names_comm("a\\x{ff}b"));
    }

    fn body_of(reply: &Reply) -> Json {
        serde_json::from_str(&reply.body).unwrap()
    }

    #[test]
    fn the_replies_have_the_documented_members() {
        let r = parsed(&request("affinity", &json!("0-3"), &json!("2-3"))).unwrap();
        let reply = done(&r, "2").unwrap();
        assert_eq!(reply.status, StatusCode::OK);
        assert_eq!(
            body_of(&reply),
            json!({"schema_version": 1, "result": "done", "call_id": CALL, "knob": "affinity",
                   "from": "0-3", "to": "2-3", "effective": "2"})
        );
        let r = parsed(&request("policy", &policy("other", 0), &policy("rr", 7))).unwrap();
        assert_eq!(body_of(&done(&r, "rr 7").unwrap())["effective"], policy("rr", 7));
        assert_eq!(body_of(&done(&parsed(&nice(0, 5)).unwrap(), "4").unwrap())["effective"], json!(4));
        assert!(done(&r, "batch 0").is_err());

        let reply = refused(Refusal::NiceBelowLimit, "below the limit");
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        assert_eq!(
            body_of(&reply),
            json!({"schema_version": 1, "error": {"check": "nice_below_limit", "class": "refused/not-allowed",
                   "message": "below the limit"}})
        );
        let reply = malformed();
        assert_eq!(reply.status, StatusCode::BAD_REQUEST);
        assert_eq!(
            body_of(&reply),
            json!({"schema_version": 1, "error": {"check": "malformed", "message": "the request is malformed"}})
        );
    }

    #[cfg(feature = "service")]
    #[test]
    fn the_call_id_rule_is_p_acts() {
        for s in [CALL, "3F1C2A4E-9B7D-4C2E-8F10-2A3B4C5D6E7F", "3f1c2a4e-9b7d-3c2e-8f10-2a3b4c5d6e7f", "", "x"] {
            assert_eq!(is_call_id(s), p_act::call::CallId::parse(s).is_ok(), "{s}");
        }
    }
}
