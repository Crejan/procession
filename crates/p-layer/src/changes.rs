//! The change routes of the view socket, for the CLI and the TUI on the host (S1 A):
//!
//! ```text
//! POST /api/threads/<tid>/tuning      { "affinity"?: "0-3", "policy"?: "fifo", "priority"?: 10, "nice"?: 5 }
//! POST /api/irqs/<n>/affinity         { "cpus": "0-3" }
//! GET  /api/changes
//! POST /api/changes/<id>/revert
//! ```
//!
//! A caller who is an administrator (root, or a member of `admin_group`) tunes any thread, a kernel thread and an
//! IRQ thread included, bound by no limit of the target; an IRQ's affinity is theirs alone. Anyone else is refused
//! `not_admin` on an IRQ and tunes only threads that are their own, as before. The route decides nothing of this: the
//! engine does, at each act.
//!
//! The person is the caller: the uid the kernel read from the socket, as a login. A change is accepted only on a
//! connection that passed a file descriptor with its first message ([`crate::fdpass`]), so a connection that came
//! through a forwarded port changes nothing. The TCP listener has no identity and serves none of these routes.
//!
//! `tuning` reads the thread, takes its live values as `from`, and makes one act through the engine for each knob
//! given, in the order affinity, policy, nice, each checked by the same table as an agent's act. The first refusal
//! ends it; what was applied before it is in `applied` of the refusal's body and can be undone. A knob whose value
//! the thread has already is left alone.
//!
//! ```json
//! 200 {"schema_version":1,"result":"done","tid":4243,"changes":[{ one body of POST /act, done }, ...]}
//! 422 {"schema_version":1,"error":{"check":"...","class":"...","message":"..."},"applied":[...]}
//! ```
//!
//! `changes` lists the caller's acts in the engine's record, oldest first:
//!
//! ```json
//! {"schema_version":1,"changes":[{"id":"<call>","tgid":4242,"tid":4243,"comm":"worker","knob":"nice",
//!   "from":"0","to":"5","effective":"5","time":1767225600}]}
//! ```
//!
//! An act on an IRQ has `knob` `irq_affinity`, `irq` in place of `tgid` and `tid` (null), and `comm` `irq <n>`.
//!
//! `revert` takes the call of one of them, or the first eight or more characters of it that no other has.

use std::sync::Arc;
use std::time::UNIX_EPOCH;

use axum::extract::Request;
use axum::http::{Method, StatusCode, header};
use axum::response::Response;
use p_roc::sys::{Knobs, SystemKnobs};
use p_roc::{CpuSet, Policy, task};

use crate::act::{self, Knob, Values};
use crate::authz::{NewPolicy, Refusal};
use crate::engine::{Act, Engine, IrqRequest, new_call_id};
use crate::person;
use crate::server::{AppState, CHANGE_BODY_TIMEOUT, Caller, Passed, json, refusal};
use crate::view::{SCHEMA_VERSION, shown_comm};

/// The shortest start of a call that `revert` takes.
pub const MIN_ID_CHARS: usize = 8;

/// A route of this module.
pub(crate) enum Route {
    Tuning(i32),
    IrqAffinity(u32),
    List,
    Revert(String),
}

/// The route `path` names, if it is one of these.
pub(crate) fn route(path: &str) -> Option<Route> {
    if path == "/api/changes" {
        return Some(Route::List);
    }
    if let Some(rest) = path.strip_prefix("/api/threads/") {
        let tid = rest.strip_suffix("/tuning")?;
        return tid.bytes().all(|b| b.is_ascii_digit()).then(|| tid.parse().ok()).flatten().map(Route::Tuning);
    }
    if let Some(rest) = path.strip_prefix("/api/irqs/") {
        let irq = rest.strip_suffix("/affinity")?;
        return irq.bytes().all(|b| b.is_ascii_digit()).then(|| irq.parse().ok()).flatten().map(Route::IrqAffinity);
    }
    let id = path.strip_prefix("/api/changes/")?.strip_suffix("/revert")?;
    Some(Route::Revert(id.to_owned()))
}

#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct IrqTuning {
    cpus: String,
}

/// What a tuning asks for: the members given, each checked at the act.
#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct Tuning {
    pub(crate) affinity: Option<String>,
    pub(crate) policy: Option<String>,
    pub(crate) priority: Option<u8>,
    pub(crate) nice: Option<i32>,
}

fn bad_reply(why: &str) -> act::Reply {
    let body =
        serde_json::json!({ "schema_version": SCHEMA_VERSION, "error": { "check": "malformed", "message": why } });
    act::Reply { status: StatusCode::BAD_REQUEST, body: body.to_string() }
}

fn refused_reply(r: Refusal) -> act::Reply {
    act::refused(r, "refused before acting; nothing changed")
}

fn bad(why: &str) -> Response {
    let reply = bad_reply(why);
    json(reply.status, reply.body)
}

fn refused(r: Refusal) -> Response {
    let reply = refused_reply(r);
    json(reply.status, reply.body)
}

/// The route served, or the answer that refuses it.
pub(crate) async fn serve(state: Arc<AppState>, route: Route, req: Request) -> Response {
    let Some(&Caller::Local { uid, .. }) = req.extensions().get::<Caller>() else {
        return refusal(StatusCode::FORBIDDEN, "identity", "this listener has no identity and serves no change route");
    };
    let Some(engine) = state.changes.clone() else {
        return refusal(StatusCode::NOT_FOUND, "path", "no such path, or not built");
    };
    let wanted = if matches!(route, Route::List) { Method::GET } else { Method::POST };
    if req.method() != wanted {
        return refusal(StatusCode::METHOD_NOT_ALLOWED, "method", "wrong method for this route");
    }
    if matches!(route, Route::List) {
        return list(&engine, uid);
    }
    if req.headers().contains_key(header::ORIGIN) {
        return refusal(StatusCode::FORBIDDEN, "origin", "a change with Origin is refused");
    }
    if !req.extensions().get::<Passed>().is_some_and(|p| p.0) {
        return refusal(
            StatusCode::FORBIDDEN,
            "descriptor",
            "a change is accepted only on a connection that passed a file descriptor with its first message",
        );
    }
    match route {
        Route::Tuning(tid) => tuning(engine, uid, tid, req).await,
        Route::IrqAffinity(irq) => irq_affinity(engine, uid, irq, req).await,
        Route::Revert(id) => revert(engine, uid, id).await,
        Route::List => unreachable!("served above"),
    }
}

fn list(engine: &Engine<person::System>, uid: u32) -> Response {
    let changes: Vec<serde_json::Value> = engine.acts_of(uid).iter().map(shown).collect();
    json(StatusCode::OK, serde_json::json!({ "schema_version": SCHEMA_VERSION, "changes": changes }).to_string())
}

fn shown(a: &Act) -> serde_json::Value {
    let (knob, from, to) = a.describe();
    let time = a.time.duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut shown = serde_json::json!({
        "id": a.call_id, "tgid": a.tgid, "tid": a.tid, "comm": a.comm, "knob": knob, "from": from, "to": to,
        "effective": a.effective, "time": time,
    });
    if let Some(irq) = a.irq() {
        shown["irq"] = irq.into();
        shown["tgid"] = serde_json::Value::Null;
        shown["tid"] = serde_json::Value::Null;
    }
    shown
}

/// The revert reads the account database and the knobs: on the blocking pool, as every other act is, so that a slow
/// directory parks no more than the threads made for it and not the listeners.
async fn revert(engine: Arc<Engine<person::System>>, uid: u32, id: String) -> Response {
    tokio::task::spawn_blocking(move || revert_blocking(&engine, uid, &id)).await.unwrap_or_else(|_| {
        let reply = crate::act::failed();
        json(reply.status, reply.body)
    })
}

fn revert_blocking(engine: &Engine<person::System>, uid: u32, id: &str) -> Response {
    let hex = id.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b) || b == b'-');
    if id.len() < MIN_ID_CHARS || id.len() > 36 || !hex {
        return bad("the id is the start of a call: eight or more characters of 0-9, a-f and -");
    }
    let mut knobs = SystemKnobs { root: engine.root().clone() };
    let reply = engine.revert(uid, id, &mut knobs, &mut |line| eprintln!("{line}"));
    json(reply.status, reply.body)
}

/// The JSON body of a change request, or the answer that refuses it.
pub(crate) async fn json_body(req: Request) -> Result<axum::body::Bytes, Box<Response>> {
    let json = req.headers().get(header::CONTENT_TYPE).and_then(|v| v.to_str().ok()) == Some("application/json");
    if !json {
        return Err(Box::new(refusal(StatusCode::UNSUPPORTED_MEDIA_TYPE, "content_type", "not application/json")));
    }
    let read = axum::body::to_bytes(req.into_body(), act::MAX_BODY_BYTES);
    match tokio::time::timeout(CHANGE_BODY_TIMEOUT, read).await {
        Ok(Ok(body)) => Ok(body),
        _ => Err(Box::new(bad("the body did not arrive in time or is too large"))),
    }
}

async fn irq_affinity(engine: Arc<Engine<person::System>>, uid: u32, irq: u32, req: Request) -> Response {
    let body = match json_body(req).await {
        Ok(body) => body,
        Err(response) => return *response,
    };
    let Ok(tuning) = serde_json::from_slice::<IrqTuning>(&body) else {
        return bad("the body is not an IRQ's tuning: cpus only");
    };
    let Ok(to) = CpuSet::parse_list(&tuning.cpus) else { return bad("cpus is not a CPU list") };
    let done = tokio::task::spawn_blocking(move || tune_irq(&engine, uid, irq, to)).await;
    done.unwrap_or_else(|_| {
        let reply = act::failed();
        json(reply.status, reply.body)
    })
}

fn tune_irq(engine: &Engine<person::System>, uid: u32, irq: u32, to: CpuSet) -> Response {
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused(r),
    };
    let mut knobs = SystemKnobs { root: engine.root().clone() };
    // What the person is shown as `from` is the live value; a caller who is no administrator has the IRQ refused by
    // the engine before it is read again, and sees only what the IRQs view shows anyone.
    let from = match knobs.irq_affinity(irq) {
        Ok(from) => from,
        Err(e) if p_roc::sys::is_gone(&e) => return refused(Refusal::IrqGone),
        Err(_) => return refused(Refusal::FactsUnreadable),
    };
    let done = |body: Vec<serde_json::Value>| {
        let body =
            serde_json::json!({ "schema_version": SCHEMA_VERSION, "result": "done", "irq": irq, "changes": body });
        json(StatusCode::OK, body.to_string())
    };
    if from == to && engine.is_admin(uid) == Ok(true) {
        return done(Vec::new());
    }
    let request = IrqRequest { login, call_id: new_call_id(), irq, from, to };
    let reply = engine.irq_act(uid, &request, &mut knobs, &mut |line| eprintln!("{line}"));
    match serde_json::from_str::<serde_json::Value>(&reply.body) {
        Ok(body) if reply.status == StatusCode::OK => done(vec![body]),
        _ => json(reply.status, reply.body),
    }
}

async fn tuning(engine: Arc<Engine<person::System>>, uid: u32, tid: i32, req: Request) -> Response {
    let body = match json_body(req).await {
        Ok(body) => body,
        Err(response) => return *response,
    };
    let Ok(tuning) = serde_json::from_slice::<Tuning>(&body) else {
        return bad("the body is not a tuning: affinity, policy, priority and nice only");
    };
    let done = tokio::task::spawn_blocking(move || tune(&engine, uid, tid, &tuning)).await;
    let reply = done.unwrap_or_else(|_| act::failed());
    json(reply.status, reply.body)
}

/// What a tuning asks for, read against the thread's values.
fn wanted(tuning: &Tuning, now: &task::ThreadFacts) -> Result<Vec<Knob>, Box<act::Reply>> {
    let (bad, refused) = (|why: &str| Box::new(bad_reply(why)), |r: Refusal| Box::new(refused_reply(r)));
    let mut knobs = Vec::new();
    if let Some(list) = &tuning.affinity {
        let to = CpuSet::parse_list(list).map_err(|_| bad("affinity is not a CPU list"))?;
        if to != now.cpus {
            knobs.push(Knob::Affinity(Values { from: now.cpus.clone(), to }));
        }
    }
    if tuning.policy.is_some() || tuning.priority.is_some() {
        let current = now.scheduling;
        let policy = match tuning.policy.as_deref() {
            Some(word) => Policy::from_short(word).filter(|p| matches!(p, Policy::Other | Policy::Fifo | Policy::Rr)),
            None => Some(current.policy),
        };
        let policy = policy.ok_or_else(|| bad("policy is other, fifo or rr"))?;
        let priority = match (tuning.priority, policy) {
            (Some(p), _) => p,
            (None, Policy::Other) => 0,
            (None, _) => return Err(bad("a realtime policy needs a priority")),
        };
        let to = NewPolicy::from_parts(policy, priority)
            .ok_or_else(|| bad("a priority is for fifo and rr; other has none"))?;
        let from = NewPolicy::from_parts(current.policy, current.rt_priority)
            .ok_or_else(|| refused(Refusal::PolicyNotOffered))?;
        if to != from {
            knobs.push(Knob::Policy(Values { from, to }));
        }
    }
    if let Some(to) = tuning.nice
        && to != now.scheduling.nice
    {
        knobs.push(Knob::Nice(Values { from: now.scheduling.nice, to }));
    }
    Ok(knobs)
}

/// One thread's tuning, as the route answers it: each knob given is one act through the engine, the first refusal ends
/// it.
pub(crate) fn tune(engine: &Engine<person::System>, uid: u32, tid: i32, tuning: &Tuning) -> act::Reply {
    if tid <= 0 {
        return bad_reply("the tid is above 0");
    }
    let root = engine.root();
    let gone =
        |e: &p_roc::Error| refused_reply(if e.is_gone() { Refusal::ThreadGone } else { Refusal::FactsUnreadable });
    let tgid = match task::read_status(root, tid, tid) {
        Ok(status) => status.tgid,
        Err(e) => return gone(&e),
    };
    let facts = match task::read_thread_facts(root, tgid, tid) {
        Ok(facts) => facts,
        Err(e) => return gone(&e),
    };
    tune_facts(engine, uid, &facts, tuning, false)
}

/// [`tune`] for a thread whose facts are read. With `person_only` (an approved call through the service) the acts are the
/// person's, within their rows, also where the account is an administrator's.
pub(crate) fn tune_facts(
    engine: &Engine<person::System>,
    uid: u32,
    facts: &task::ThreadFacts,
    tuning: &Tuning,
    person_only: bool,
) -> act::Reply {
    let (tgid, tid) = (facts.tgid, facts.tid);
    let knobs = match wanted(tuning, facts) {
        Ok(knobs) => knobs,
        Err(reply) => return *reply,
    };
    let login = match engine.login_of(uid) {
        Ok(login) => login,
        Err(r) => return refused_reply(r),
    };
    let admin = match engine.is_admin(uid) {
        _ if person_only => false,
        Ok(admin) => admin,
        Err(r) => return refused_reply(r),
    };
    let mut sysknobs = SystemKnobs { root: engine.root().clone() };
    let mut applied: Vec<serde_json::Value> = Vec::new();
    for knob in knobs {
        let request = act::Request {
            login: login.clone(),
            call_id: new_call_id(),
            tgid,
            tid,
            start_time: facts.start_time,
            comm: shown_comm(&facts.stat_comm),
            knob,
        };
        let log = &mut |line: &str| eprintln!("{line}");
        let reply = if admin {
            engine.act_admin(uid, &request, &mut sysknobs, log)
        } else {
            engine.act_as(Some(uid), &request, &mut sysknobs, log)
        };
        let Ok(mut body) = serde_json::from_str::<serde_json::Value>(&reply.body) else {
            return reply;
        };
        if reply.status == StatusCode::OK {
            applied.push(body);
            continue;
        }
        if !applied.is_empty() {
            body["applied"] = applied.into();
        }
        return act::Reply { status: reply.status, body: body.to_string() };
    }
    let body =
        serde_json::json!({ "schema_version": SCHEMA_VERSION, "result": "done", "tid": tid, "changes": applied });
    act::Reply { status: StatusCode::OK, body: body.to_string() }
}
